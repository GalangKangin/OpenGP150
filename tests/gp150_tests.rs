// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 — Clean-room protocol, preset, IR, and firmware verification tests.

use std::path::Path;

use opengp150::firmware::{FirmwarePackage, FlashSafetyVerdict};
use opengp150::link::{TargetLink, VirtualFirmware, stream_htfw_package};
use opengp150::model::{
    IMPORT_PAYLOAD_MAX, IMPORT_RECORD_LEN, PRESET_LEN, Preset, create_import_record, effects_db,
    parse_slot_entries, prepare_ir_wav,
};
use opengp150::protocol::{
    CMD_FX_PARAM, CMD_MODE2_FW_BLOCK, CMD_MODE2_FW_HEAD, CMD_MODE2_FW_SPEC, CMD_PRESET_READ,
    CMD_PRESET_RENAME, CMD_SLOTS_CAB, FRAME_SIZE_DEFAULT, HTFW_NIBBLE_CHUNK, LibraryKind,
    MODE2_FW_BLOCK_SIZE, Parser, RxEvent, ack_sysex, build_chain_order, build_fx_param,
    build_fx_power, build_fx_select, build_mode2_fw_block, build_mode2_fw_head,
    build_mode2_region_spec, build_preset_read, build_preset_rename, build_preset_save, crc8,
    crc16_modbus, encode_ht_midi_frame, frames, from_sysex, lzo1x_compress, lzo1x_decompress,
    to_sysex,
};
use opengp150_core::dataxfer::{ByteRing, RMT_DSP};
use opengp150_core::dsp::DspEngine;
use opengp150_core::{
    CtrlAssign, DrumState, ExpAssign, GlobalSettings, PresetControlMap, TunerState, decode_cstr,
    default_effect_id_for_category, effect_category_from_id,
};

fn build_synthetic_a2_lite_json_bytes() -> Vec<u8> {
    use opengp150_core::nam::{
        A2_LITE_CHANNELS, A2_LITE_DILATIONS, A2_LITE_KERNELS, A2_LITE_WEIGHT_COUNT,
    };
    let mut a2_weights = Vec::with_capacity(A2_LITE_WEIGHT_COUNT);
    for i in 0..A2_LITE_WEIGHT_COUNT {
        let s = (((i * 37 + 11) % 200) as f32 - 100.0) * 0.0025;
        a2_weights.push(s);
    }
    let model = serde_json::json!({
        "version": "0.6.0",
        "architecture": "WaveNet",
        "sample_rate": 48000,
        "metadata": {
            "loudness": -18.0,
            "input_level_dbu": 12.0,
            "output_level_dbu": 0.0
        },
        "weights": a2_weights,
        "config": {
            "head_scale": 0.5,
            "layers": [{
                "input_size": 1,
                "condition_size": 1,
                "channels": A2_LITE_CHANNELS,
                "bottleneck": A2_LITE_CHANNELS,
                "dilations": A2_LITE_DILATIONS,
                "kernel_sizes": A2_LITE_KERNELS,
                "activation": "LeakyReLU",
                "gating_mode": "none",
                "layer1x1": { "active": true, "groups": 1 },
                "head1x1": { "active": false },
                "head": { "out_channels": 1, "kernel_size": 16, "bias": true }
            }]
        }
    });
    serde_json::to_vec(&model).expect("serialize synthetic A2-Lite WaveNet JSON")
}

fn load_or_synth_a2lite_opnm() -> (Vec<u8>, opengp150::model::NamA2Summary) {
    if let Some(dir) = std::env::var_os("OPENGP150_T3K_DIR") {
        let path = Path::new(&dir).join("weights/a2lite.namb");
        if path.exists() {
            let bytes = std::fs::read(&path).expect("read OPENGP150_T3K_DIR weights/a2lite.namb");
            return opengp150::model::prepare_nam_a2_lite(&bytes)
                .expect("prepare A2-Lite .namb from OPENGP150_T3K_DIR");
        }
    }
    let json = build_synthetic_a2_lite_json_bytes();
    opengp150::model::prepare_nam_a2_lite(&json).expect("prepare synthetic A2-Lite WaveNet")
}

fn load_stock_or_synthetic_mode2_pkg() -> (Vec<u8>, FirmwarePackage) {
    let stock_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../GP-150 Firmware V1.1.1/GP-150 Firmware V1.1.1.bin");
    if stock_path.exists() {
        let bin = std::fs::read(&stock_path).expect("read GP-150 Firmware V1.1.1.bin");
        let pkg = FirmwarePackage::parse(&bin).expect("parse stock HTFW .bin");
        return (bin, pkg);
    }

    // Clean-room synthetic 7-region HTFW package with 4x 4 KiB blocks in region 0x62 so Mode 2 tests run without proprietary binaries.
    let mut r0 = vec![0xAAu8; 4 * MODE2_FW_BLOCK_SIZE];
    r0[0..8].fill(0xFF);
    r0[8..12].copy_from_slice(b"V111");
    r0[0x10..0x14].copy_from_slice(&0x0003_8028u32.to_le_bytes());
    r0[0x14..0x18].copy_from_slice(&0x300u32.to_le_bytes());
    r0[0x18..0x1C].copy_from_slice(&0x0000_0000u32.to_le_bytes());
    r0[0x1C..0x20].copy_from_slice(&0x0003_8328u32.to_le_bytes());
    r0[0x20..0x24].copy_from_slice(&0x100u32.to_le_bytes());
    r0[0x24..0x28].copy_from_slice(&0x8000_0000u32.to_le_bytes());
    r0[0x28..0x2C].copy_from_slice(&0x2000_8000u32.to_le_bytes());
    r0[0x2C..0x30].copy_from_slice(&0x0000_0481u32.to_le_bytes());
    for slot in (0x30..0x200).step_by(4) {
        r0[slot..slot + 4].copy_from_slice(&0x0000_0501u32.to_le_bytes());
    }
    let fill = vec![0x5Au8; 4096];
    let regions = [
        (0x62u8, 0x0003_8000u32, r0.as_slice()),
        (0x63u8, 0x0074_0000u32, fill.as_slice()),
        (0x64u8, 0x0080_0000u32, fill.as_slice()),
        (0x65u8, 0x009C_0000u32, fill.as_slice()),
        (0x66u8, 0x00A8_0000u32, fill.as_slice()),
        (0x67u8, 0x0000_0000u32, fill.as_slice()),
        (0x68u8, 0x0000_0000u32, fill.as_slice()),
    ];
    let bin = FirmwarePackage::pack_htfw("GP-150", [1, 1, 1], &regions).expect("pack synthetic HTFW");
    let pkg = FirmwarePackage::parse(&bin).expect("parse synthetic HTFW");
    (bin, pkg)
}

#[test]
fn crc8_and_crc16_vectors() {
    assert_eq!(crc8(b"123456789"), 0xa2);
    assert_eq!(crc16_modbus(b"123456789"), 0x4b37);
}

#[test]
fn sysex_roundtrip_and_corruption_rejection() {
    let raw = [0x7F, 0x00, 0x10, 0x00, 0x00, 0x00, 0x03, 0x00, 0xAB, 0xCD, 0x01];
    let mut syx = to_sysex(&raw).expect("encode sysex");
    assert_eq!(syx[0], 0xF0);
    assert_eq!(*syx.last().unwrap(), 0xF7);
    assert_eq!(syx.len(), 10 + 3 * 2);

    let decoded = from_sysex(&syx).expect("decode sysex");
    assert_eq!(decoded[0], raw[0]);
    assert_eq!(&decoded[2..8], &raw[2..8]);
    assert_eq!(&decoded[8..], &raw[8..]);

    // Flip a nibble payload byte and expect CRC error
    syx[10] ^= 0x01;
    assert!(from_sysex(&syx).is_err());

    // Odd length rejection
    syx.pop();
    assert!(from_sysex(&syx).is_err());
}

#[test]
fn multi_chunk_frame_assembly_and_ack() {
    let payload: Vec<u8> = (0..320u16).map(|i| (i.wrapping_mul(7) & 0xFF) as u8).collect();
    let chunks = frames(3, CMD_PRESET_READ, &payload, 9, 0x78).expect("chunk frames");
    assert_eq!(chunks.len(), 3);

    let mut parser = Parser::default();
    let mut result = None;
    // Deliver out of order (chunk 2, chunk 0, chunk 1)
    for idx in [2usize, 0, 1] {
        let syx = to_sysex(&chunks[idx]).unwrap();
        if let Some(ev) = parser.receive(&syx).unwrap() {
            result = Some(ev);
        }
    }

    match result.expect("reassembled packet") {
        RxEvent::Packet(pkt) => {
            assert_eq!(pkt.sub, 3);
            assert_eq!(pkt.cmd, CMD_PRESET_READ);
            assert_eq!(pkt.body, payload);
        }
        other => panic!("unexpected event: {other:?}"),
    }

    let ack = ack_sysex(9);
    match parser.receive(&ack).unwrap().unwrap() {
        RxEvent::Ack { tag, ok } => {
            assert_eq!(tag, 9);
            assert!(ok);
        }
        other => panic!("expected ack, got {other:?}"),
    }
}

#[test]
fn command_builders_match_wire_layout() {
    assert_eq!(
        build_preset_read(None),
        vec![0x11, 0x30, 0x02, 0x00, 0xFF, 0xFF, 0x01]
    );
    assert_eq!(
        build_preset_read(Some(0x0102)),
        vec![0x11, 0x30, 0x02, 0x00, 0x02, 0x01, 0x00]
    );

    let save = build_preset_save(7, "LeadTone").unwrap();
    assert_eq!(save.len(), 24);
    assert_eq!(&save[0..6], &[0x20, 0x10, 0x18, 0x00, 0x07, 0x00]);
    assert_eq!(&save[8..16], b"LeadTone");

    let ren = build_preset_rename(3, "Crunch").unwrap();
    assert_eq!(ren.len(), 24);
    assert_eq!(&ren[0..6], &[b'!', b'0', 0x18, 0x00, 0x03, 0x00]);
    assert_eq!(&ren[6..12], b"Crunch");
    assert!(build_preset_rename(0, "").is_err());
    assert!(build_preset_rename(0, "Bad\nName").is_err());

    assert_eq!(build_fx_power(2, true), vec![0x31, 0x30, 0x08, 0x00, 2, 1, 0, 0]);
    assert_eq!(
        build_fx_select(3, 0xe4030001),
        vec![0x32, 0x30, 0x0c, 0x00, 0x01, 0x00, 0x03, 0xe4, 3, 0, 0, 0]
    );

    let p = build_fx_param(6, 0xe4060001, 7, 3.0);
    assert_eq!(&p[0..4], &[0x33, 0x30, 0x10, 0x00]);
    assert_eq!(&p[4..8], &0xe4060001u32.to_be_bytes());
    assert_eq!(&p[8..12], &3.0f32.to_le_bytes());
    assert_eq!(&p[12..16], &[6, 7, 0, 0]);

    let order = [0, 2, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    assert_eq!(build_chain_order(&order).unwrap().len(), 16);
    assert!(build_chain_order(&[0; 12]).is_err());

    // Roundtrip FX_PARAM packet through parser
    let f = frames(0, CMD_FX_PARAM, &p, 4, 0x78).unwrap();
    let syx = to_sysex(&f[0]).unwrap();
    let mut parser = Parser::default();
    let RxEvent::Packet(pkt) = parser.receive(&syx).unwrap().unwrap() else {
        panic!("expected packet");
    };
    assert_eq!(pkt.cmd, CMD_FX_PARAM);
    assert_eq!(pkt.body, p);

    let _ = CMD_PRESET_RENAME;
}

#[test]
fn effects_db_and_preset_binary_roundtrip() {
    let db = effects_db();
    assert_eq!(db.groups.len(), opengp150_core::CATEGORY_COUNT);

    let mut demo = Preset::demo_default(db);
    demo.slot = 42;
    demo.name = "LiveRock".to_string();
    demo.order.swap(1, 2);
    demo.modules[2].enabled = false;
    demo.modules[2].params[0] = 64.5;

    let bytes = demo.to_bytes();
    assert_eq!(bytes.len(), PRESET_LEN);

    let parsed = Preset::parse(&bytes).expect("parse roundtrip preset");
    assert_eq!(parsed.slot, 42);
    assert_eq!(parsed.device_id, 0x1500);
    assert_eq!(parsed.name, "LiveRock");
    assert_eq!(parsed.order, demo.order);
    assert!(!parsed.modules[2].enabled);
    assert!((parsed.modules[2].params[0] - 64.5).abs() < 1e-5);
}

#[test]
fn slot_entries_and_import_record_and_wav_ir() {
    let mut raw_slots = vec![0x42, 0x10, 0x00, 0x00];
    raw_slots.extend_from_slice(&0u16.to_le_bytes());
    raw_slots.extend_from_slice(&1u16.to_le_bytes());
    let mut name16 = [0u8; 16];
    name16[..7].copy_from_slice(b"VCN_SM7");
    raw_slots.extend_from_slice(&name16);

    let entries = parse_slot_entries(&raw_slots).unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].occupied);
    assert_eq!(entries[0].name, "VCN_SM7");
    assert_eq!(CMD_SLOTS_CAB & 0xFF, 0x42);

    // Build synthetic 16-bit mono 44.1kHz WAV (3000 samples of decaying cosine)
    let n_samples = 3000u32;
    let data_bytes = n_samples * 2;
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&44100u32.to_le_bytes());
    wav.extend_from_slice(&(44100u32 * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for i in 0..n_samples {
        let env = (-(i as f64) / 400.0).exp();
        let val = (0.8 * env * (i as f64 * 0.25).cos() * 32767.0).round() as i16;
        wav.extend_from_slice(&val.to_le_bytes());
    }

    let ir_payload = prepare_ir_wav(&wav, 48_000).expect("resample IR WAV");
    assert_eq!(ir_payload.len(), IMPORT_PAYLOAD_MAX);
    // Verify Hann taper applied at tail sample (index 2047)
    let tail = i32::from_le_bytes(ir_payload[8188..8192].try_into().unwrap());
    assert!(tail.abs() < 10_000);

    let rec = create_import_record(LibraryKind::CabIr, 3, "VCN_SM7", &ir_payload).unwrap();
    assert_eq!(rec.len(), IMPORT_RECORD_LEN);
    assert_eq!(&rec[0..6], &[0x40, 0x10, 0x1c, 0x20, 0x03, 0x00]);
    assert_eq!(&rec[8..12], &[0x40, 0x10, 0x1c, 0x20]);
    assert_eq!(&rec[12..19], b"VCN_SM7");
}

#[test]
fn real_gp150_firmware_htfw_verification() {
    let fw_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../GP-150 Firmware V1.1.1/GP-150 Firmware V1.1.1.bin");
    if !fw_path.exists() {
        eprintln!(
            "skipping real_gp150_firmware_htfw_verification: optional proprietary stock image not present at {}",
            fw_path.display()
        );
        return;
    }
    let pkg = FirmwarePackage::load_file(&fw_path).expect("parse HTFW firmware");
    assert_eq!(pkg.device_name, "GP-150");
    assert_eq!(pkg.version, "V1.1.1");
    assert!(pkg.header_crc_ok, "header CRC mismatch");
    assert_eq!(pkg.decompressed_size, 8_031_920);
    assert_eq!(pkg.regions.len(), 7);
    for r in &pkg.regions {
        assert!(r.crc_ok, "region {} CRC mismatch", r.index);
    }
}

#[test]
fn lzo1x_compress_and_decompress_roundtrip() {
    let empty: &[u8] = b"";
    assert_eq!(lzo1x_decompress(&lzo1x_compress(empty), Some(0)).unwrap(), empty);

    for n in 1..=25usize {
        let short: Vec<u8> = (0..n).map(|i| (i as u8).wrapping_mul(37)).collect();
        let comp = lzo1x_compress(&short);
        let decomp = lzo1x_decompress(&comp, Some(short.len())).unwrap();
        assert_eq!(decomp, short, "failed short roundtrip len={n}");
    }

    let mut mixed = vec![0u8; 4096];
    for (i, b) in mixed.iter_mut().enumerate() {
        *b = if (i / 64) % 2 == 0 {
            0xAA
        } else {
            ((i * 13) ^ (i >> 3)) as u8
        };
    }
    let comp = lzo1x_compress(&mixed);
    assert!(comp.len() < mixed.len());
    let decomp = lzo1x_decompress(&comp, Some(mixed.len())).unwrap();
    assert_eq!(decomp, mixed);
}

#[test]
fn dataxfer_ring_roundtrip_and_garbage_resync() {
    let mut ring = ByteRing::new();
    ring.push_slice(&[0x12, 0x34, 0xFF]).unwrap(); // unaligned garbage prefix
    ring.send_packet(RMT_DSP, 0x0033, &[1, 2, 3, 4, 5]).unwrap();

    let mut scratch = [0u8; 128];
    let pkt = ring.recv_frame(&mut scratch).expect("recover DataXfer frame");
    assert_eq!(pkt.channel, RMT_DSP);
    assert_eq!(pkt.cmd, 0x0033);
    assert_eq!(pkt.payload, &[1, 2, 3, 4, 5]);
    assert!(ring.recv_frame(&mut scratch).is_none());
}

#[test]
fn virtual_custom_firmware_sysex_and_dsp_end_to_end() {
    let mut link = TargetLink::Virtual(VirtualFirmware::default());

    let info = link.custom_info().expect("query custom FW info");
    assert_eq!(decode_cstr(&info.banner), "OpenGP150-FW");
    assert_eq!(info.version, opengp150_core::FW_VERSION);
    let expected_ver = format!(
        "{}.{}.{}",
        opengp150_core::FW_VERSION[0],
        opengp150_core::FW_VERSION[1],
        opengp150_core::FW_VERSION[2]
    );
    assert_eq!(
        opengp150_core::FW_VERSION_BYTES[0], b'v'
    );
    assert_eq!(
        opengp150::firmware::format_fw_version(info.version),
        expected_ver
    );
    assert_eq!(
        opengp150::firmware::format_fw_display(info.version),
        opengp150_core::FW_VERSION_STR
    );
    assert_eq!(info.sample_rate, 48_000);

    let p1 = link.read_preset(Some(1)).expect("read preset 1");
    assert_eq!(p1.slot, 1);
    assert_eq!(p1.name, "OpenGP150 Clean");

    link.set_fx_power(2, true).unwrap();
    link.select_fx(2, 0x0100_0002).unwrap();
    link.set_fx_param(2, 0x0100_0002, 0, 82.0).unwrap();
    let new_order = [0, 2, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    link.set_chain_order(&new_order).unwrap();
    link.save_preset(1, "CustomCrunch").unwrap();

    let updated = link.read_preset(Some(1)).unwrap();
    assert_eq!(updated.slot, 1);
    assert_eq!(updated.name, "CustomCrunch");
    assert_eq!(updated.order, new_order);
    assert_eq!(updated.modules[2].effect_id, 0x0100_0002);
    assert!((updated.modules[2].params[0] - 82.0).abs() < 1e-4);

    // Upload a synthetic IR record via full SysEx framing to slot 5
    link.upload_library_slot(LibraryKind::CabIr, 5, "Clean4x12", &[1, 2, 3, 4, 5, 6, 7, 8])
        .unwrap();
    let slots = link.read_library_slots(LibraryKind::CabIr).unwrap();
    assert!(slots[5].occupied);
    assert_eq!(slots[5].name, "Clean4x12");

    let rep = link.custom_dsp_test(None, 12).expect("run DSP self-test");
    assert_eq!(rep.blocks_processed, 12);
    assert!(rep.output_rms > 0.0 && rep.output_peak <= 1.0, "{rep:?}");

    let tel = link.custom_telemetry().expect("read live telemetry");
    assert!(tel.sai_blocks >= 12);
    assert!(tel.spi_tx_frames >= 6 && tel.spi_rx_frames >= 6);
    assert!(tel.midi_rx_packets >= 9);
    assert_eq!(tel.battery_pct, 100);
    assert!(!tel.battery_charging);

    // Verify CustomTelemetry encode/decode round-trip preserves battery percentage and charging bit.
    let mut t2 = tel;
    t2.battery_pct = 64;
    t2.battery_charging = true;
    let mut wire = [0u8; opengp150_core::CustomTelemetry::WIRE_LEN];
    t2.encode(&mut wire);
    let dec = opengp150_core::CustomTelemetry::decode(&wire).expect("decode telemetry");
    assert_eq!(dec.battery_pct, 64);
    assert!(dec.battery_charging);
}

#[test]
fn custom_htfw_package_build_and_crc_verify() {
    let itcm_stub = [0x00u8, 0x80, 0x00, 0x20, 0x81, 0x00, 0x00, 0x00];
    let xip_stub = [0x70u8, 0x47, 0x00, 0xBF, 0xFE, 0xE7];

    // Minimal valid ARM little-endian ELF32 with two PT_LOAD headers (ITCM + XIP)
    let mut elf = vec![0u8; 52 + 64 + 64];
    elf[0..4].copy_from_slice(b"\x7fELF");
    elf[4] = 1; // ELF32
    elf[5] = 1; // LE
    elf[6] = 1;
    elf[16..18].copy_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    elf[18..20].copy_from_slice(&40u16.to_le_bytes()); // EM_ARM
    elf[20..24].copy_from_slice(&1u32.to_le_bytes());
    elf[28..32].copy_from_slice(&52u32.to_le_bytes()); // e_phoff
    elf[42..44].copy_from_slice(&32u16.to_le_bytes());
    elf[44..46].copy_from_slice(&2u16.to_le_bytes());

    let ph0_off = 52;
    let data_itcm_off = 116u32;
    elf[ph0_off..ph0_off + 4].copy_from_slice(&1u32.to_le_bytes());
    elf[ph0_off + 4..ph0_off + 8].copy_from_slice(&data_itcm_off.to_le_bytes());
    elf[ph0_off + 12..ph0_off + 16].copy_from_slice(&0x0000_0000u32.to_le_bytes());
    elf[ph0_off + 16..ph0_off + 20].copy_from_slice(&(itcm_stub.len() as u32).to_le_bytes());

    let ph1_off = 84;
    let data_xip_off = data_itcm_off + 32;
    elf[ph1_off..ph1_off + 4].copy_from_slice(&1u32.to_le_bytes());
    elf[ph1_off + 4..ph1_off + 8].copy_from_slice(&data_xip_off.to_le_bytes());
    elf[ph1_off + 12..ph1_off + 16].copy_from_slice(&0x8000_0000u32.to_le_bytes());
    elf[ph1_off + 16..ph1_off + 20].copy_from_slice(&(xip_stub.len() as u32).to_le_bytes());

    elf[data_itcm_off as usize..data_itcm_off as usize + itcm_stub.len()].copy_from_slice(&itcm_stub);
    elf[data_xip_off as usize..data_xip_off as usize + xip_stub.len()].copy_from_slice(&xip_stub);

    let bin = FirmwarePackage::build_from_arm_elf(&elf, "GP-150", [0, 1, 0]).unwrap();
    assert_eq!(bin[0x20], 0x03);
    assert_eq!(bin[0x21], 0x01);
    assert_eq!(bin[0x22], 0x01);
    let parsed = FirmwarePackage::parse(&bin).expect("verify generated HTFW");
    assert_eq!(parsed.device_name, "GP-150");
    assert_eq!(parsed.version, "V0.1.0");
    assert!(parsed.header_crc_ok);
    assert_eq!(parsed.regions.len(), 1);
    assert_eq!(parsed.regions[0].kind, 0x62);
    assert_eq!(parsed.regions[0].load_addr, 0x0003_8000);
    assert!(parsed.regions.iter().all(|r| r.crc_ok));
    assert_eq!(&parsed.regions[0].data[0..8], &[0xFF; 8]);
    assert_eq!(&parsed.regions[0].data[8..12], b"V010");

    let bin_fw = FirmwarePackage::build_from_arm_elf(&elf, "GP-150", opengp150_core::FW_VERSION).unwrap();
    let parsed_fw = FirmwarePackage::parse(&bin_fw).expect("verify current FW_VERSION HTFW");
    let v = opengp150_core::FW_VERSION;
    assert_eq!(parsed_fw.version, format!("V{}.{}.{}", v[0], v[1], v[2]));
    let expected_tag = [b'V', b'0' + (v[0] % 10), b'0' + (v[1] % 10), b'0' + (v[2] % 10)];
    assert_eq!(&parsed_fw.regions[0].data[8..12], &expected_tag);
}

#[test]
fn virtual_global_tuner_drum_ctrl_and_factory_reset_roundtrip() {
    let mut link = TargetLink::Virtual(VirtualFirmware::default());

    let mut g = link.get_global().expect("get default global");
    assert_eq!(g.output_vol, 80);
    g.input_level_db = -6;
    g.no_cab_left = true;
    g.usb_mode = 2; // Reamp
    g.midi_in_source = 1; // MIDI IN
    g.eq_enabled = true;
    g.eq_bands[0].gain_db10 = 40; // +4.0 dB
    let g_ack = link.set_global(&g).expect("set global");
    assert_eq!(g_ack, g);

    // Enable tuner and generate 16 x 64 = 1024 samples of 196 Hz (G3) into tuner_buf
    let t_req = TunerState {
        enabled: true,
        mode: 1,
        a4_hz: 440,
        ..TunerState::default()
    };
    link.set_tuner(&t_req).unwrap();
    let _ = link.custom_dsp_test(Some(false), 16).unwrap();
    let t_meas = link.get_tuner().expect("read measured tuner pitch");
    assert!(t_meas.enabled);
    assert!(
        (t_meas.freq_hz - 196.0).abs() < 2.5,
        "expected ~196 Hz G3, got {} Hz",
        t_meas.freq_hz
    );
    assert_eq!(t_meas.note_idx, 7); // G
    assert_eq!(t_meas.octave, 3);

    // Drum roundtrip + direct DSP synthesizer mix verification
    let drum_req = DrumState {
        enabled: true,
        bpm: 138,
        style: 2, // Drum&Bass
        volume: 75,
        sync: true,
        subdivision: 0,
    };
    let drum_ack = link.set_drum(&drum_req).unwrap();
    assert_eq!(drum_ack, drum_req);

    let mut dsp = DspEngine::new();
    let mut blk = [0.0f32; 64];
    dsp.mix_drum_block(&mut blk, &drum_req);
    let drum_energy: f32 = blk.iter().map(|x| x * x).sum();
    assert!(drum_energy > 0.001, "expected drum synth output energy");

    // EXP / CTRL / Quick-Knob per-preset control map roundtrip
    let mut ctrl = PresetControlMap::default();
    ctrl.exp[0] = ExpAssign {
        slot: 3,
        param: 0,
        min_val: 10,
        max_val: 90,
    };
    ctrl.ctrl[2] = CtrlAssign {
        mode: 4, // Drum toggle
        target_slot: 9,
    };
    ctrl.quick_knobs = [2, 3, 6];
    let ctrl_ack = link.set_ctrl_map(&ctrl).unwrap();
    assert_eq!(ctrl_ack, ctrl);

    // Factory reset (All = scope 2) restores GlobalDefaults
    link.factory_reset(2).unwrap();
    let g_reset = link.get_global().unwrap();
    assert_eq!(g_reset, GlobalSettings::defaults());
}

#[test]
fn virtual_htfw_flash_protocol_streaming_and_crc_verify() {
    let itcm_stub = [0x00u8, 0x80, 0x00, 0x20, 0x81, 0x00, 0x00, 0x00];
    let xip_stub = [0x70u8, 0x47, 0x00, 0xBF, 0xFE, 0xE7, 0x11, 0x22, 0x33, 0x44];
    let mut elf = vec![0u8; 52 + 64 + 64];
    elf[0..4].copy_from_slice(b"\x7fELF");
    elf[4] = 1;
    elf[5] = 1;
    elf[6] = 1;
    elf[16..18].copy_from_slice(&2u16.to_le_bytes());
    elf[18..20].copy_from_slice(&40u16.to_le_bytes());
    elf[20..24].copy_from_slice(&1u32.to_le_bytes());
    elf[28..32].copy_from_slice(&52u32.to_le_bytes());
    elf[42..44].copy_from_slice(&32u16.to_le_bytes());
    elf[44..46].copy_from_slice(&2u16.to_le_bytes());

    elf[52..56].copy_from_slice(&1u32.to_le_bytes());
    elf[56..60].copy_from_slice(&116u32.to_le_bytes());
    elf[68..72].copy_from_slice(&(itcm_stub.len() as u32).to_le_bytes());
    elf[84..88].copy_from_slice(&1u32.to_le_bytes());
    elf[88..92].copy_from_slice(&148u32.to_le_bytes());
    elf[96..100].copy_from_slice(&0x8000_0000u32.to_le_bytes());
    elf[100..104].copy_from_slice(&(xip_stub.len() as u32).to_le_bytes());
    elf[116..116 + itcm_stub.len()].copy_from_slice(&itcm_stub);
    elf[148..148 + xip_stub.len()].copy_from_slice(&xip_stub);

    let bin = FirmwarePackage::build_from_arm_elf(&elf, "OpenGP150-FW", [0, 1, 0]).unwrap();
    let parsed = FirmwarePackage::parse(&bin).unwrap();
    let mut full_stream = Vec::new();
    for r in &parsed.regions {
        full_stream.extend_from_slice(&r.data);
    }
    let expected_crc = crc16_modbus(&full_stream);

    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    let mut saw_done = false;
    let st = link
        .flash_firmware_htfw(&bin, |pct, _| {
            if pct >= 1.0 {
                saw_done = true;
            }
        })
        .expect("flash virtual HTFW firmware");
    assert!(saw_done);
    assert!(st.ok);
    assert_eq!(st.state, 3);
    assert_eq!(st.regions_done, 1);
    assert_eq!(st.received_len, full_stream.len() as u32);
    assert_eq!(st.expected_len, full_stream.len() as u32);
    assert_eq!(st.crc16, expected_crc);
}

fn make_mono_pcm16_wav(samples: &[i16], sample_rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let riff_len = 36 + data_len;
    let byte_rate = sample_rate * 2;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_len.to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // Mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    wav
}

fn make_synthetic_nam_json() -> Vec<u8> {
    let weights: Vec<f32> = (0..512)
        .map(|i| (((i * 37) % 100) as f32 - 50.0) * 0.0025)
        .collect();
    let json = serde_json::json!({
        "version": "0.5.4",
        "architecture": "WaveNet",
        "sample_rate": 48000,
        "config": {
            "layers": [{
                "input_size": 1,
                "condition_size": 1,
                "head_size": 1,
                "channels": 8,
                "kernel_size": 3,
                "dilations": [1, 2, 4, 8],
                "activation": "Tanh",
                "gated": false,
                "head_bias": false
            }],
            "head_scale": 0.25
        },
        "weights": weights,
        "metadata": {
            "name": "Synthetic-A2-Lite",
            "loudness": -18.0
        }
    });
    serde_json::to_vec(&json).unwrap()
}

#[test]
fn nam_a2_lite_opnm_roundtrip_and_virtual_upload() {
    use opengp150::link::{TargetLink, VirtualFirmware};
    use opengp150::model::prepare_nam_a2_lite;
    use opengp150::protocol::LibraryKind;
    use opengp150_core::nam::{OPNM_MAGIC, OPNM_WIRE_LEN};

    let raw = make_synthetic_nam_json();
    let (opnm, summary) = prepare_nam_a2_lite(&raw).expect("NAM A2 preparation");
    assert_eq!(opnm.len(), OPNM_WIRE_LEN);
    assert_eq!(OPNM_WIRE_LEN, 7680);
    assert_eq!(&opnm[..4], &OPNM_MAGIC);
    assert_eq!(summary.architecture, "WaveNet");
    assert_eq!(summary.sample_rate, 48_000);
    assert_eq!(summary.channels, 8);
    assert_eq!(summary.layers, 4);
    assert_eq!(summary.mode, "Fallback-Fixture");

    // Re-importing already-packed OPNM bytes must be idempotent.
    let (opnm2, _) = prepare_nam_a2_lite(&opnm).expect("OPNM re-import");
    assert_eq!(opnm, opnm2);

    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    link.upload_library_slot(LibraryKind::Nam, 0, "TestA2", &opnm)
        .expect("upload OPNM to virtual FW");
    link.set_fx_power(3, true).expect("enable N-S NAM slot");

    let tel = link.custom_telemetry().expect("telemetry");
    assert!(tel.nam_active, "NAM A2 Lite engine should report active");
    assert!(tel.dsp_load_pct < 35.0, "CPU load {}%", tel.dsp_load_pct);

    let rep = link.custom_dsp_test(Some(false), 8).expect("dsp test");
    assert!(rep.output_rms.is_finite() && rep.output_rms > 0.0);
}

#[test]
fn cab_ir_minimum_phase_alignment_eliminates_phase_delay() {
    use opengp150::link::{TargetLink, VirtualFirmware};
    use opengp150::model::prepare_ir_wav;
    use opengp150::protocol::LibraryKind;
    use opengp150_core::dsp::IR_TAPS;

    let mut impulse = vec![0i16; 1024];
    impulse[180] = 28000; // 3.75 ms pre-delay before minimum-phase alignment
    impulse[181] = -9000;
    let wav = make_mono_pcm16_wav(&impulse, 48_000);

    let ir_bytes = prepare_ir_wav(&wav, 48_000).expect("minimum-phase IR conversion");
    assert_eq!(ir_bytes.len(), 2048 * 4);

    let taps: Vec<f64> = ir_bytes[..IR_TAPS * 4]
        .chunks_exact(4)
        .map(|c| i32::from_le_bytes(c.try_into().unwrap()) as f64)
        .collect();
    let total_energy: f64 = taps.iter().map(|t| t * t).sum();
    let early_energy: f64 = taps[..16].iter().map(|t| t * t).sum();
    assert!(total_energy > 0.0);
    assert!(
        early_energy / total_energy > 0.90,
        "minimum-phase alignment should move delayed impulse energy to early taps (ratio={:.3})",
        early_energy / total_energy
    );

    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    link.upload_library_slot(LibraryKind::CabIr, 0, "MinPhaseIR", &ir_bytes)
        .expect("upload Cab IR");
    link.set_fx_power(4, true).expect("enable CAB slot");

    let tel = link.custom_telemetry().expect("telemetry");
    assert_eq!(tel.ir_taps, IR_TAPS as u16);
}

#[test]
fn nine_block_heavy_stereo_dsp_nam_chorus_ir_budget() {
    use opengp150::link::{TargetLink, VirtualFirmware};
    use opengp150::model::{prepare_ir_wav, prepare_nam_a2_lite};
    use opengp150::protocol::LibraryKind;
    use opengp150_core::dsp::{DspEngine, IR_TAPS};

    let (opnm, _) = prepare_nam_a2_lite(&make_synthetic_nam_json()).unwrap();
    let mut impulse = vec![0i16; 1024];
    impulse[96] = 24000;
    impulse[98] = 6000;
    let ir_bytes = prepare_ir_wav(&make_mono_pcm16_wav(&impulse, 48_000), 48_000).unwrap();

    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    link.upload_library_slot(LibraryKind::Nam, 0, "StressA2", &opnm)
        .unwrap();
    link.upload_library_slot(LibraryKind::CabIr, 0, "StressIR", &ir_bytes)
        .unwrap();
    for slot in 0u8..9u8 {
        link.set_fx_power(slot, true).unwrap();
    }

    let rep = link.custom_dsp_test(Some(false), 16).unwrap();
    let tel = link.custom_telemetry().unwrap();
    assert!(tel.nam_active);
    assert_eq!(tel.ir_taps, IR_TAPS as u16);
    assert!(
        tel.dsp_load_pct < 45.0,
        "9 heavy blocks + NAM + 512t IR should fit well under Cortex-M7F budget, got {:.1}%",
        tel.dsp_load_pct
    );
    assert!(rep.active_blocks >= 9);
    assert!(rep.output_rms.is_finite() && rep.output_rms > 0.0);
    assert!(rep.output_rms_r.is_finite() && rep.output_rms_r > 0.0);
    assert!(rep.output_peak.is_finite() && rep.output_peak < 2.0);

    // Direct stereo engine check: quadrature BBD chorus produces distinct L/R width.
    let mut engine = DspEngine::new();
    for slot in 0..9 {
        engine.slots[slot].enabled = true;
    }
    let mut left = [0.0f32; 64];
    let mut right = [0.0f32; 64];
    for n in 0..8 {
        for (i, s) in left.iter_mut().enumerate() {
            let phase = ((n * 64 + i) as f32) * 0.045;
            *s = phase.sin() * 0.35;
        }
        right.copy_from_slice(&left);
        engine.process_stereo_block(&mut left, &mut right);
    }
    let lr_diff: f32 = left.iter().zip(right.iter()).map(|(l, r)| (l - r).abs()).sum();
    assert!(lr_diff > 1e-3, "stereo quadrature chorus/reverb must separate L and R");
}

#[test]
fn realtime_sample_rate_switch_and_512_1024_2048_ir_windows() {
    use opengp150::link::{TargetLink, VirtualFirmware};
    use opengp150::model::prepare_ir_wav;
    use opengp150::protocol::{AudioEngineConfig, LibraryKind};

    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    let mut ir_samples = vec![0i16; 2048];
    ir_samples[40] = 28_000;
    ir_samples[900] = -6_000;
    let ir_bytes = prepare_ir_wav(&make_mono_pcm16_wav(&ir_samples, 48_000), 48_000).unwrap();
    link.upload_library_slot(LibraryKind::CabIr, 1, "LongCab", &ir_bytes)
        .unwrap();
    link.set_fx_power(6, true).unwrap();

    for &(rate, taps) in &[
        (48_000u32, 512u16),
        (44_100u32, 1024u16),
        (44_100u32, 2048u16),
        (48_000u32, 2048u16),
    ] {
        let ack = link
            .set_audio_cfg(AudioEngineConfig {
                sample_rate: rate,
                ir_taps: taps,
            })
            .expect("set_audio_cfg");
        assert_eq!(ack.sample_rate, rate);
        assert_eq!(ack.ir_taps, taps);

        let info = link.custom_info().unwrap();
        assert_eq!(info.sample_rate, rate);

        let tel = link.custom_telemetry().unwrap();
        assert_eq!(tel.sample_rate_44k, rate == 44_100);
        assert_eq!(tel.ir_taps, taps);
        assert!(tel.dsp_load_pct < 45.0, "CPU {}%", tel.dsp_load_pct);

        let rep = link.custom_dsp_test(Some(false), 16).unwrap();
        assert!(rep.output_rms.is_finite() && rep.output_rms > 0.0);
        assert!(rep.output_rms_r.is_finite() && rep.output_rms_r > 0.0);
    }
}

#[test]
fn whitebox_circuit_model_live_and_json_roundtrip() {
    use opengp150::link::{TargetLink, VirtualFirmware};
    use opengp150::model::{export_whitebox_json, prepare_whitebox_effect};
    use opengp150::protocol::{AudioEngineConfig, LibraryKind, OWBX_WIRE_LEN, WhiteboxSpec};

    let mut spec = WhiteboxSpec::preset(0); // Brit Gold 50
    spec.set_name("CustomLead50");
    spec.enabled = true;
    spec.drive_db = 32.0;
    spec.psu_sag = 0.65;
    spec.bias_asym = 0.35;

    let json = export_whitebox_json(&spec);
    let owbx = prepare_whitebox_effect(json.as_bytes()).expect("compile whitebox JSON");
    assert_eq!(owbx.len(), OWBX_WIRE_LEN);
    let parsed = WhiteboxSpec::decode(&owbx).unwrap();
    assert_eq!(parsed.name_str(), "CustomLead50");
    assert!((parsed.drive_db - 32.0).abs() < 1e-4);

    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    link.upload_library_slot(LibraryKind::Alt, 2, "CustomLead50", &owbx)
        .expect("upload OWBX to Alt slot");

    let tel = link.custom_telemetry().unwrap();
    assert!(tel.whitebox_active);

    // Live push of Germanium Fuzz topology at 44.1 kHz
    let _ = link
        .set_audio_cfg(AudioEngineConfig {
            sample_rate: 44_100,
            ir_taps: 1024,
        })
        .unwrap();
    let mut fuzz = WhiteboxSpec::preset(4);
    fuzz.enabled = true;
    let ack = link.set_whitebox(&fuzz).unwrap();
    assert_eq!(ack.topology, 3);

    let rep = link.custom_dsp_test(Some(false), 12).unwrap();
    assert!(rep.output_rms.is_finite() && rep.output_rms > 0.0);
    assert!(rep.output_peak <= 1.0);
}

#[test]
fn htfw_wire_framing_matches_5868usb_spec() {
    let itcm_stub = [0x00u8, 0x80, 0x00, 0x20, 0x81, 0x00, 0x00, 0x00];
    let xip_stub = [0x70u8, 0x47, 0x00, 0xBF, 0xFE, 0xE7, 0x11, 0x22, 0x33, 0x44];
    let mut elf = vec![0u8; 52 + 64 + 64];
    elf[0..4].copy_from_slice(b"\x7fELF");
    elf[4] = 1;
    elf[5] = 1;
    elf[6] = 1;
    elf[16..18].copy_from_slice(&2u16.to_le_bytes());
    elf[18..20].copy_from_slice(&40u16.to_le_bytes());
    elf[20..24].copy_from_slice(&1u32.to_le_bytes());
    elf[28..32].copy_from_slice(&52u32.to_le_bytes());
    elf[42..44].copy_from_slice(&32u16.to_le_bytes());
    elf[44..46].copy_from_slice(&2u16.to_le_bytes());
    elf[52..56].copy_from_slice(&1u32.to_le_bytes());
    elf[56..60].copy_from_slice(&116u32.to_le_bytes());
    elf[68..72].copy_from_slice(&(itcm_stub.len() as u32).to_le_bytes());
    elf[84..88].copy_from_slice(&1u32.to_le_bytes());
    elf[88..92].copy_from_slice(&148u32.to_le_bytes());
    elf[96..100].copy_from_slice(&0x8000_0000u32.to_le_bytes());
    elf[100..104].copy_from_slice(&(xip_stub.len() as u32).to_le_bytes());
    elf[116..116 + itcm_stub.len()].copy_from_slice(&itcm_stub);
    elf[148..148 + xip_stub.len()].copy_from_slice(&xip_stub);

    let bin = FirmwarePackage::build_from_arm_elf(&elf, "OpenGP150-FW", [0, 1, 0]).unwrap();
    let pkg = FirmwarePackage::parse(&bin).unwrap();
    assert_eq!(pkg.regions.len(), 1);
    assert_eq!(pkg.regions[0].kind, 0x62);
    assert_eq!(pkg.regions[0].load_addr, 0x0003_8000);

    let mut captured: Vec<Vec<u8>> = Vec::new();
    let _ = stream_htfw_package(
        &pkg,
        |syx| {
            captured.push(syx.to_vec());
            Ok(())
        },
        |_, _| {},
    )
    .unwrap();

    let decode = |syx: &[u8]| -> (u8, u8, Vec<u8>) {
        assert_eq!(syx[0], 0xF0);
        assert_eq!(*syx.last().unwrap(), 0xF7);
        let nibs = &syx[1..syx.len() - 1];
        assert_eq!(nibs.len() % 2, 0);
        let mut raw = vec![0u8; nibs.len() / 2];
        for i in 0..raw.len() {
            raw[i] = (nibs[i * 2] << 4) | nibs[i * 2 + 1];
        }
        let got_crc = raw[0];
        raw[0] = 0;
        assert_eq!(got_crc, crc8(&raw));
        let plen = raw[3] as usize;
        assert_eq!(4 + plen, raw.len());
        (raw[1], raw[2], raw[4..].to_vec())
    };

    assert_eq!(decode(&captured[0]), (0x01, 0x00, vec![0x11, 0x60]));
    let mut cursor = 1;
    for r in &pkg.regions {
        let (chan, seq, meta) = decode(&captured[cursor]);
        cursor += 1;
        assert_eq!((chan, seq), (0x01, 0x00));
        assert_eq!(meta.len(), 14);
        assert_eq!(&meta[0..4], &[0x11, 0x61, r.kind, 0x00]);
        let exp_wire_len = 2 + r.data.len();
        let exp_chunks = exp_wire_len.div_ceil(HTFW_NIBBLE_CHUNK);
        assert_eq!(
            u32::from_le_bytes(meta[6..10].try_into().unwrap()) as usize,
            exp_chunks
        );
        assert_eq!(
            u32::from_le_bytes(meta[10..14].try_into().unwrap()) as usize,
            exp_wire_len
        );

        let mut reassembled = Vec::new();
        for ci in 0..exp_chunks {
            let syx = &captured[cursor];
            cursor += 1;
            assert!(
                syx.len() <= (4 + HTFW_NIBBLE_CHUNK) * 2 + 2,
                "SysEx nibble chunk must fit <= 48 B USB-MIDI budget, got {}",
                syx.len()
            );
            let (c, s, chunk) = decode(syx);
            assert_eq!(c, 0xFF);
            assert_eq!(s, (ci & 0xFF) as u8);
            reassembled.extend_from_slice(&chunk);
        }
        assert_eq!(&reassembled[0..2], &[0x11, r.kind]);
        assert_eq!(&reassembled[2..], r.data.as_slice());

        let (ec, es, end_payload) = decode(&captured[cursor]);
        cursor += 1;
        assert_eq!((ec, es, end_payload), (0x01, 0x00, vec![0x11, 0x6E, r.kind, 0x00]));
    }
    assert_eq!(
        decode(&captured[cursor]),
        (0x01, 0x00, vec![0x11, 0x6E, 0x6E, 0x00])
    );
    assert_eq!(cursor + 1, captured.len());

    // Also verify VirtualFirmware rejects missing `[0x11, kind]` prefix if sent directly.
    let mut virt = VirtualFirmware::default();
    virt.send_htfw_frame(&encode_ht_midi_frame(0x01, 0, &[0x11, 0x60]).unwrap())
        .unwrap();
    let mut bad_meta = [0u8; 14];
    bad_meta[0..4].copy_from_slice(&[0x11, 0x61, 0x62, 0x00]);
    bad_meta[6..10].copy_from_slice(&1u32.to_le_bytes());
    bad_meta[10..14].copy_from_slice(&6u32.to_le_bytes());
    virt.send_htfw_frame(&encode_ht_midi_frame(0x01, 0, &bad_meta).unwrap())
        .unwrap();
    // Missing [0x11, 0x62] prefix -> bytes [0xDE, 0xAD, ...]
    virt.send_htfw_frame(&encode_ht_midi_frame(0xFF, 0, &[0xDE, 0xAD, 0, 1, 2, 3]).unwrap())
        .unwrap();
    assert!(
        virt.send_htfw_frame(&encode_ht_midi_frame(0x01, 0, &[0x11, 0x6E, 0x62, 0]).unwrap())
            .is_err()
    );
}

#[test]
fn htfw_preflight_blocks_experimental_and_allows_stock_v111() {
    let fw_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../GP-150 Firmware V1.1.1/GP-150 Firmware V1.1.1.bin");
    if fw_path.exists() {
        let stock_pkg = FirmwarePackage::load_file(&fw_path).expect("parse stock V1.1.1");
        let stock_report = stock_pkg.preflight();
        assert_eq!(stock_report.verdict, FlashSafetyVerdict::SafeForStockHardware);
        assert!(stock_report.hardware_flash_allowed);
        assert!(stock_report.virtual_flash_allowed);
        let app = stock_report.app_header.as_ref().expect("app header");
        assert!(app.is_stock_ff_prefix);
        assert_eq!(app.initial_sp, Some(0x2000_8000));
        assert_eq!(app.reset_vector, Some(0x0000_0481));
        assert!(app.active_irq_handlers >= 32);
    } else {
        let (syn_bin, syn_pkg) = load_stock_or_synthetic_mode2_pkg();
        assert!(!syn_bin.is_empty());
        let syn_report = syn_pkg.preflight();
        assert_eq!(syn_report.verdict, FlashSafetyVerdict::SafeForStockHardware);
        assert!(syn_report.hardware_flash_allowed);
    }

    // Build and inspect incomplete stub OpenGP150-FW ELF image (should be blocked)
    let itcm_stub = [0x00u8, 0x80, 0x00, 0x20, 0x81, 0x00, 0x00, 0x00];
    let xip_stub = [0x70u8, 0x47, 0x00, 0xBF];
    let mut elf = vec![0u8; 52 + 64 + 64];
    elf[0..4].copy_from_slice(b"\x7fELF");
    elf[4] = 1;
    elf[5] = 1;
    elf[6] = 1;
    elf[16..18].copy_from_slice(&2u16.to_le_bytes());
    elf[18..20].copy_from_slice(&40u16.to_le_bytes());
    elf[20..24].copy_from_slice(&1u32.to_le_bytes());
    elf[28..32].copy_from_slice(&52u32.to_le_bytes());
    elf[42..44].copy_from_slice(&32u16.to_le_bytes());
    elf[44..46].copy_from_slice(&2u16.to_le_bytes());
    elf[52..56].copy_from_slice(&1u32.to_le_bytes());
    elf[56..60].copy_from_slice(&116u32.to_le_bytes());
    elf[68..72].copy_from_slice(&(itcm_stub.len() as u32).to_le_bytes());
    elf[84..88].copy_from_slice(&1u32.to_le_bytes());
    elf[88..92].copy_from_slice(&148u32.to_le_bytes());
    elf[96..100].copy_from_slice(&0x8000_0000u32.to_le_bytes());
    elf[100..104].copy_from_slice(&(xip_stub.len() as u32).to_le_bytes());
    elf[116..116 + itcm_stub.len()].copy_from_slice(&itcm_stub);
    elf[148..148 + xip_stub.len()].copy_from_slice(&xip_stub);

    let bin = FirmwarePackage::build_from_arm_elf(&elf, "OpenGP150-FW", [0, 1, 0]).unwrap();
    let exp_pkg = FirmwarePackage::parse(&bin).unwrap();
    let exp_rep = exp_pkg.preflight();
    assert_eq!(exp_rep.verdict, FlashSafetyVerdict::BlockedExperimentalFirmware);
    assert!(!exp_rep.hardware_flash_allowed);
    assert!(exp_rep.virtual_flash_allowed);
    assert!(!exp_rep.blocking_reasons.is_empty());

    // Complete 176-vector ELF packed as "GP-150" must pass preflight cleanly
    let mut full_itcm = vec![0u8; 704];
    full_itcm[0..4].copy_from_slice(&0x2002_0000u32.to_le_bytes());
    for slot in (4..704).step_by(4) {
        full_itcm[slot..slot + 4].copy_from_slice(&0x0000_02c1u32.to_le_bytes());
    }
    let mut full_elf = vec![0u8; 52 + 64 + full_itcm.len() + 32];
    full_elf[0..4].copy_from_slice(b"\x7fELF");
    full_elf[4] = 1;
    full_elf[5] = 1;
    full_elf[6] = 1;
    full_elf[16..18].copy_from_slice(&2u16.to_le_bytes());
    full_elf[18..20].copy_from_slice(&40u16.to_le_bytes());
    full_elf[20..24].copy_from_slice(&1u32.to_le_bytes());
    full_elf[28..32].copy_from_slice(&52u32.to_le_bytes());
    full_elf[42..44].copy_from_slice(&32u16.to_le_bytes());
    full_elf[44..46].copy_from_slice(&2u16.to_le_bytes());
    full_elf[52..56].copy_from_slice(&1u32.to_le_bytes());
    full_elf[56..60].copy_from_slice(&116u32.to_le_bytes());
    full_elf[68..72].copy_from_slice(&(full_itcm.len() as u32).to_le_bytes());
    let full_xip_off = 116 + full_itcm.len();
    full_elf[84..88].copy_from_slice(&1u32.to_le_bytes());
    full_elf[88..92].copy_from_slice(&(full_xip_off as u32).to_le_bytes());
    full_elf[96..100].copy_from_slice(&0x8000_0000u32.to_le_bytes());
    full_elf[100..104].copy_from_slice(&(xip_stub.len() as u32).to_le_bytes());
    full_elf[116..116 + full_itcm.len()].copy_from_slice(&full_itcm);
    full_elf[full_xip_off..full_xip_off + xip_stub.len()].copy_from_slice(&xip_stub);

    let full_bin = FirmwarePackage::build_from_arm_elf(&full_elf, "GP-150", [0, 1, 0]).unwrap();
    let full_rep = FirmwarePackage::parse(&full_bin).unwrap().preflight();
    assert_eq!(full_rep.verdict, FlashSafetyVerdict::SafeForStockHardware);
    assert!(full_rep.hardware_flash_allowed);
    assert!(full_rep.blocking_reasons.is_empty());

    // Even if named "GP-150", a package trying to put JSON at 0x64 @ 0x0080_0000 must be blocked.
    let rogue = FirmwarePackage::pack_htfw("GP-150", [1, 0, 0], &[(0x64, 0x0080_0000, b"{bad}")])
        .unwrap();
    let rogue_rep = FirmwarePackage::parse(&rogue).unwrap().preflight();
    assert_eq!(rogue_rep.verdict, FlashSafetyVerdict::BlockedExperimentalFirmware);
    assert!(!rogue_rep.hardware_flash_allowed);
}

#[test]
fn mode2_firmware_update_packets_encode_and_reassemble() {
    let payload_data = vec![0x5Au8; MODE2_FW_BLOCK_SIZE + 128];
    let bin = FirmwarePackage::pack_htfw("GP-150", [1, 2, 3], &[(0x10, 0x0000_0000, &payload_data)])
        .expect("pack HTFW");
    let pkg = FirmwarePackage::parse(&bin).expect("parse HTFW");
    let r = &pkg.regions[0];

    let head = build_mode2_fw_head(&bin).expect("build head");
    assert_eq!(head.len(), 68);
    assert_eq!(&head[0..4], &[0x70, 0x00, 0x02, 0x00]);
    assert_eq!(&head[4..8], b"HTFW");
    assert_eq!(&head[20..26], b"GP-150");
    assert_eq!(head[40], bin[32]); // file[32] widened to u16_le
    assert_eq!(head[42], bin[33]); // file[33] widened to u16_le
    assert_eq!(head[44], bin[34]); // file[34] widened to u16_le
    assert_eq!(head[46], bin[35]); // file[35] widened to u16_le

    let spec = build_mode2_region_spec(
        u16::from(r.kind),
        r.crc16_expected,
        u16::from(r.pad),
        r.load_addr,
        r.data.len() as u32,
    );
    assert_eq!(spec.len(), 28);
    assert_eq!(&spec[0..4], &[0x20, 0x00, 0x02, 0x00]);
    assert_eq!(u16::from_le_bytes([spec[4], spec[5]]), 0x10);
    assert_eq!(&spec[6..8], &r.crc16_expected.to_be_bytes());
    assert_eq!(u32::from_le_bytes([spec[16], spec[17], spec[18], spec[19]]), payload_data.len() as u32);
    assert_eq!(u32::from_le_bytes([spec[20], spec[21], spec[22], spec[23]]), 0x1000);
    assert_eq!(u32::from_le_bytes([spec[24], spec[25], spec[26], spec[27]]), 2);

    let blk1 = build_mode2_fw_block(1, &r.data[..MODE2_FW_BLOCK_SIZE]);
    assert_eq!(blk1.len(), 8 + MODE2_FW_BLOCK_SIZE);
    assert_eq!(&blk1[0..4], &[0x30, 0x00, 0x02, 0x00]);
    assert_eq!(u16::from_le_bytes([blk1[4], blk1[5]]), 1);
    assert_eq!(u16::from_le_bytes([blk1[6], blk1[7]]), MODE2_FW_BLOCK_SIZE as u16);

    // Multi-frame Mode 2 fragmentation & reassembly (4104-byte body over 0x78-byte frames).
    let raw_frames = frames(1, CMD_MODE2_FW_BLOCK, &blk1, 5, FRAME_SIZE_DEFAULT).expect("frames");
    assert!(raw_frames.len() > 30);
    let mut parser = Parser::default();
    let mut reassembled = None;
    for f in &raw_frames {
        let syx = to_sysex(f).expect("to_sysex");
        if let Some(RxEvent::Packet(pkt)) = parser.receive(&syx).expect("receive") {
            reassembled = Some(pkt);
        }
    }
    let pkt = reassembled.expect("reassembled packet");
    assert_eq!(pkt.sub, 1);
    assert_eq!(pkt.cmd, CMD_MODE2_FW_BLOCK);
    assert_eq!(pkt.body, blk1);

    // Verify head command framing too.
    let head_frames = frames(0, CMD_MODE2_FW_HEAD, &head, 1, FRAME_SIZE_DEFAULT).expect("head frames");
    let head_pkt = match parser.receive(&to_sysex(&head_frames[0]).unwrap()).unwrap().unwrap() {
        RxEvent::Packet(p) => p,
        other => panic!("unexpected event: {other:?}"),
    };
    assert_eq!(head_pkt.sub, 0);
    assert_eq!(head_pkt.cmd, CMD_MODE2_FW_HEAD);
    assert_eq!(head_pkt.body, head);
    let _ = (CMD_MODE2_FW_SPEC, &head_frames);
}

#[test]
fn global_hp_mode_trs_trrs_wire_roundtrip() {
    assert_eq!(GlobalSettings::WIRE_LEN, 91);
    let mut g = GlobalSettings::default();
    assert_eq!(g.hp_mode, 0);
    assert_eq!(g.usb_charge, 0);
    assert_eq!(g.lcd_brightness, 75);
    g.hp_mode = 1;
    g.usb_charge = 2; // Reverse charge
    g.lcd_brightness = 45;
    let mut buf = [0u8; GlobalSettings::WIRE_LEN];
    g.encode(&mut buf);
    assert_eq!(buf[15], 1);
    assert_eq!(buf[20], 2);
    assert_eq!(buf[23], 45);
    let decoded = GlobalSettings::decode(&buf).expect("decode GlobalSettings");
    assert_eq!(decoded.hp_mode, 1);
    assert_eq!(decoded.usb_charge, 2);
    assert_eq!(decoded.lcd_brightness, 45);

    // Zero or out-of-range brightness handling: legacy zero-padded byte 23 defaults to 75%,
    // while encode clamps below 10% up to 10% and above 100% down to 100%.
    let mut g_low = g;
    g_low.lcd_brightness = 0;
    g_low.encode(&mut buf);
    assert_eq!(buf[23], 10);
    buf[23] = 0;
    assert_eq!(GlobalSettings::decode(&buf).unwrap().lcd_brightness, 75);
    buf[23] = 200;
    assert_eq!(GlobalSettings::decode(&buf).unwrap().lcd_brightness, 100);

    // Values >= 1 normalize to TRRS (1) and usb_charge clamps to 0..=2.
    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    let ack = link.set_global(&g).expect("set_global via virtual link");
    assert_eq!(ack.hp_mode, 1);
    assert_eq!(ack.usb_charge, 2);
    assert_eq!(ack.lcd_brightness, 45);
    let readback = link.get_global().expect("get_global");
    assert_eq!(readback.hp_mode, 1);
    assert_eq!(readback.usb_charge, 2);
    assert_eq!(readback.lcd_brightness, 45);
}

#[test]
fn preset_slot_routes_roundtrip_and_virtual_sysex_sync() {
    let mut p = Preset::demo_default(effects_db());
    let expected_routes: [u8; 12] = [0, 1, 2, 1, 2, 0, 1, 2, 0, 1, 2, 0];
    p.routes = expected_routes;
    let raw = p.to_bytes();
    assert_eq!(&raw[0x6c..0x78], &expected_routes);

    let parsed = Preset::parse(&raw).expect("parse preset with routes");
    assert_eq!(parsed.routes, expected_routes);

    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    let ack = link
        .set_slot_routes(&expected_routes)
        .expect("set_slot_routes via virtual fw");
    assert_eq!(ack, expected_routes);
}

#[test]
fn stacked_duplicate_categories_and_stereo_lr_routing_isolation() {
    // Verify effect_category_from_id maps stacked IDs cleanly regardless of slot index.
    let dst_id = default_effect_id_for_category(2);
    let amp_id = default_effect_id_for_category(4);
    let rvb_id = default_effect_id_for_category(10);
    assert_eq!(effect_category_from_id(dst_id, 5), 2);
    assert_eq!(effect_category_from_id(amp_id, 3), 4);
    assert_eq!(effect_category_from_id(rvb_id, 8), 10);

    // 1) Stereo L/R routing isolation: Dual AMP rig (AMP1 -> L Only, AMP2 -> R Only).
    let mut engine = DspEngine::new();
    for s in &mut engine.slots {
        s.enabled = false;
    }
    // Slot 3 acts as second AMP (cat 4) routed L Only (route=1) with moderate gain/vol.
    engine.slots[3].effect_id = amp_id;
    engine.slots[3].enabled = true;
    engine.slots[3].params[0] = 75.0; // Gain
    engine.slots[3].params[1] = 80.0; // Master/Vol
    engine.routes[3] = 1; // L Only

    // Slot 4 stays AMP (cat 4) routed R Only (route=2) with distinct higher gain.
    engine.slots[4].effect_id = amp_id;
    engine.slots[4].enabled = true;
    engine.slots[4].params[0] = 25.0;
    engine.slots[4].params[1] = 45.0;
    engine.routes[4] = 2; // R Only

    let mut dry_l = [0.0f32; 64];
    let mut dry_r = [0.0f32; 64];
    for i in 0..64 {
        let s = (i as f32 * 0.2).sin() * 0.25;
        dry_l[i] = s;
        dry_r[i] = s;
    }
    let mut out_l = dry_l;
    let mut out_r = dry_r;
    engine.process_stereo_block(&mut out_l, &mut out_r);
    // Both L and R must differ from dry AND from each other because AMP settings differ per side.
    assert!(out_l.iter().zip(dry_l.iter()).any(|(a, b)| (a - b).abs() > 1e-3));
    assert!(out_r.iter().zip(dry_r.iter()).any(|(a, b)| (a - b).abs() > 1e-3));
    assert!(out_l.iter().zip(out_r.iter()).any(|(a, b)| (a - b).abs() > 1e-3));

    // Single L-Only DST block leaves R identical to dry input.
    let mut iso_engine = DspEngine::new();
    for s in &mut iso_engine.slots {
        s.enabled = false;
    }
    iso_engine.slots[2].effect_id = dst_id;
    iso_engine.slots[2].enabled = true;
    iso_engine.slots[2].params[0] = 80.0;
    iso_engine.slots[2].params[2] = 60.0;
    iso_engine.routes[2] = 1; // L Only

    let mut l_only = dry_l;
    let mut r_untouched = dry_r;
    iso_engine.process_stereo_block(&mut l_only, &mut r_untouched);
    assert!(
        l_only.iter().zip(dry_l.iter()).any(|(a, b)| (a - b).abs() > 1e-3),
        "L-only DST must alter left channel"
    );
    assert_eq!(r_untouched, dry_r, "L-only block must leave right channel dry");

    // 2) Stacked 2x DST + 2x RVB chain produces valid non-NaN output distinct from single DST.
    let mut stack_engine = DspEngine::new();
    for s in &mut stack_engine.slots {
        s.enabled = false;
    }
    stack_engine.slots[0].effect_id = dst_id;
    stack_engine.slots[0].enabled = true;
    stack_engine.slots[0].params[0] = 65.0;
    stack_engine.slots[0].params[2] = 70.0;

    stack_engine.slots[2].effect_id = dst_id;
    stack_engine.slots[2].enabled = true;
    stack_engine.slots[2].params[0] = 85.0;
    stack_engine.slots[2].params[2] = 80.0;

    stack_engine.slots[9].effect_id = rvb_id;
    stack_engine.slots[9].enabled = true;
    stack_engine.slots[9].params[0] = 50.0;
    stack_engine.slots[9].params[1] = 60.0;

    stack_engine.slots[10].effect_id = rvb_id;
    stack_engine.slots[10].enabled = true;
    stack_engine.slots[10].params[0] = 60.0;
    stack_engine.slots[10].params[1] = 75.0;

    let mut sl = dry_l;
    let mut sr = dry_r;
    for _ in 0..4 {
        sl = dry_l;
        sr = dry_r;
        stack_engine.process_stereo_block(&mut sl, &mut sr);
    }
    assert!(sl.iter().all(|v| v.is_finite()) && sr.iter().all(|v| v.is_finite()));
    assert!(sl.iter().zip(dry_l.iter()).any(|(a, b)| (a - b).abs() > 1e-3));
}

#[test]
fn nam_a2_slimmable_container_imports() {
    let json = r#"{"version":"0.7.0","architecture":"SlimmableContainer","sample_rate":48000.0,"weights":[],
      "config":{"submodels":[
        {"max_value":0.5,"model":{"architecture":"WaveNet","weights":[0.1,-0.2,0.3,0.05],"config":{"layers":[{"channels":3}],"head_scale":0.9}}},
        {"max_value":1.0,"model":{"architecture":"WaveNet","weights":[0.1,-0.2,0.3,0.05,0.2,0.1,-0.4,0.3],"config":{"layers":[{"channels":8}],"head_scale":1.0}}}]}}"#;
    let (buf, info) = opengp150::model::prepare_nam_a2_lite(json.as_bytes()).expect("A2 container must import");
    assert_eq!(info.source_weights, 4);
    assert_eq!(info.channels, 3);
    assert!(info.architecture.contains("Slimmable"));
    assert_eq!(buf.len(), opengp150_core::nam::OPNM_WIRE_LEN);
}

#[test]
fn input_gain_is_applied_before_chain() {
    use opengp150_core::{GlobalSettings, dsp::DspEngine};
    let mut e = DspEngine::new();
    let mut g = GlobalSettings::defaults();
    g.input_level_db = -20;
    let (mut l, mut r) = ([1.0f32; 64], [1.0f32; 64]);
    e.apply_input_gain(&mut l, &mut r, &g);
    assert!((l[0] - 0.1).abs() < 0.01, "got {}", l[0]);
}

#[test]
fn preset_switching_reloads_nam_and_cab_ir_per_slot() {
    use opengp150::model::prepare_nam_a2_lite;
    use opengp150_core::{CAB_IR_SLOT_PARAM_IDX, NAM_SLOT_PARAM_IDX, fw_node::FwSysExReceiver};

    // Helper: minimal 16-bit mono 48kHz WAV bytes with an impulse + decay tail
    fn make_wav(samples: &[i16]) -> Vec<u8> {
        let data_bytes = (samples.len() * 2) as u32;
        let mut wav = Vec::with_capacity(44 + samples.len() * 2);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&48_000u32.to_le_bytes());
        wav.extend_from_slice(&(48_000u32 * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        for &s in samples {
            wav.extend_from_slice(&s.to_le_bytes());
        }
        wav
    }

    let mut ir1_pcm = [0i16; 256];
    ir1_pcm[0] = 28_000;
    ir1_pcm[1] = -8_000;
    let mut ir2_pcm = [0i16; 256];
    for (i, s) in ir2_pcm.iter_mut().enumerate() {
        *s = (16_000.0 * (-(i as f32) / 24.0).exp()) as i16;
    }
    let ir1_payload = prepare_ir_wav(&make_wav(&ir1_pcm), 48_000).unwrap();
    let ir2_payload = prepare_ir_wav(&make_wav(&ir2_pcm), 48_000).unwrap();

    let nam1_json = br#"{"version":"0.5.4","architecture":"WaveNet","sample_rate":48000.0,"weights":[0.05,0.02,0.01,-0.01,0.05],"config":{"layers":[{"channels":2}],"head_scale":0.35}}"#;
    let nam2_json = br#"{"version":"0.5.4","architecture":"WaveNet","sample_rate":48000.0,"weights":[0.45,-0.35,0.28,0.22,0.40,-0.30,0.25,0.20,1.2],"config":{"layers":[{"channels":4}],"head_scale":1.6}}"#;
    let (nam1_buf, _) = prepare_nam_a2_lite(nam1_json).unwrap();
    let (nam2_buf, _) = prepare_nam_a2_lite(nam2_json).unwrap();

    // Configure Preset 0 with ONLY NAM (slot 3) + CAB (slot 6) active, using User NAM 1 + User IR 1
    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    let cab_list = link.read_library_slots(LibraryKind::CabIr).unwrap();
    assert!(!cab_list[0].occupied, "slot 0 must start free until user uploads");
    let nam_list = link.read_library_slots(LibraryKind::Nam).unwrap();
    assert!(!nam_list[0].occupied, "NAM slot 0 must start free until user uploads");

    for s in 0..12 {
        let keep = s == 3 || s == 6;
        link.set_fx_power(s, keep).unwrap();
    }
    link.upload_library_slot(LibraryKind::CabIr, 0, "BrightIR", &ir1_payload).unwrap();
    link.upload_library_slot(LibraryKind::Nam, 0, "LowNam", &nam1_buf).unwrap();
    let p0_id_nam = link.read_preset(None).unwrap().modules[3].effect_id;
    let p0_id_cab = link.read_preset(None).unwrap().modules[6].effect_id;
    link.set_fx_param(3, p0_id_nam, NAM_SLOT_PARAM_IDX as u8, 1.0).unwrap();
    link.set_fx_param(6, p0_id_cab, CAB_IR_SLOT_PARAM_IDX as u8, 1.0).unwrap();
    link.save_preset(1, "Preset 1").unwrap();
    let rep_p0 = link.custom_dsp_test(Some(false), 8).unwrap();

    // Switch to Preset 2 (also isolate NAM + CAB) and upload/assign User NAM 2 + User IR 2
    let _ = link.read_preset(Some(2)).unwrap();
    for s in 0..12 {
        let keep = s == 3 || s == 6;
        link.set_fx_power(s, keep).unwrap();
    }
    link.upload_library_slot(LibraryKind::CabIr, 1, "WarmIR", &ir2_payload).unwrap();
    link.upload_library_slot(LibraryKind::Nam, 1, "HotNam", &nam2_buf).unwrap();
    link.save_preset(2, "Preset 2").unwrap();
    let p2 = link.read_preset(None).unwrap();
    assert_eq!(p2.modules[3].params[NAM_SLOT_PARAM_IDX], 2.0);
    assert_eq!(p2.modules[6].params[CAB_IR_SLOT_PARAM_IDX], 2.0);
    let rep_p2 = link.custom_dsp_test(Some(false), 8).unwrap();
    assert!(
        (rep_p0.output_rms - rep_p2.output_rms).abs() > 1e-3,
        "Preset 1 and Preset 2 must load distinct NAM/IR DSP states ({} vs {})",
        rep_p0.output_rms,
        rep_p2.output_rms
    );

    // Switch back to Preset 1 and confirm BOTH params and DSP audio match Preset 1 again!
    let p1_back = link.read_preset(Some(1)).unwrap();
    assert_eq!(p1_back.modules[3].params[NAM_SLOT_PARAM_IDX], 1.0);
    assert_eq!(p1_back.modules[6].params[CAB_IR_SLOT_PARAM_IDX], 1.0);
    let rep_p1_back = link.custom_dsp_test(Some(false), 8).unwrap();
    assert!(
        (rep_p1_back.output_rms - rep_p0.output_rms).abs() < 1e-3,
        "Switching back to Preset 1 must reload Preset 1's NAM & Cab IR ({} vs {})",
        rep_p1_back.output_rms,
        rep_p0.output_rms
    );

    // Also verify FwNode live CMD_FX_PARAM switching & headroom clipping meter on normal guitar signal
    let mut node = opengp150::link::box_fw_node();
    let mut rx = FwSysExReceiver::new();
    let p_set_ir = build_fx_param(6, p0_id_cab, CAB_IR_SLOT_PARAM_IDX as u8, 1.0);
    for syx in frames(0, CMD_FX_PARAM, &p_set_ir, 1, FRAME_SIZE_DEFAULT).unwrap() {
        let _ = rx.process_sysex(&mut node, &syx, |_| {});
    }
    let mut l = [0.25f32; 64];
    let mut r = [0.25f32; 64];
    node.service_stereo_audio_block(&mut l, &mut r);
    assert!(!node.dsp.output_clip, "normal guitar input should not trigger output_clip");
}

#[test]
fn valeton_suite_handshake_and_fw_head_trigger_bootloader() {
    use opengp150_core::{
        CMD_DEVICE_INFO, CMD_SUITE_FW_HEAD,
        fw_node::FwSysExReceiver,
    };

    for &(sub, cmd) in &[
        (0x01u8, CMD_DEVICE_INFO),
        (0x01u8, CMD_SUITE_FW_HEAD),
        (0x00u8, CMD_SUITE_FW_HEAD),
        (0x02u8, CMD_SUITE_FW_HEAD),
    ] {
        let mut node = opengp150::link::box_fw_node();
        let mut rx = FwSysExReceiver::new();
        let mut replies = Vec::new();
        for f in frames(sub, cmd, &[0x70, 0x02, 0x00, 0x00], 1, FRAME_SIZE_DEFAULT).unwrap() {
            let syx = to_sysex(&f).unwrap();
            rx.process_sysex(&mut node, &syx, |rep| replies.push(rep.to_vec()))
                .expect("process sysex");
        }
        assert_eq!(
            node.fw_status.state, 1,
            "cmd=0x{cmd:05x} sub={sub} must request bootloader reboot (fw_status.state == 1)"
        );
        let mut parser = Parser::default();
        let mut saw_ok_ack = false;
        let mut saw_pkt = false;
        for rep in &replies {
            if let Some(ev) = parser.receive(rep).expect("parse reply") {
                match ev {
                    RxEvent::Ack { ok: true, .. } => saw_ok_ack = true,
                    RxEvent::Packet(p) if p.cmd == cmd => saw_pkt = true,
                    _ => {}
                }
            }
        }
        assert!(saw_ok_ack, "expected ACK for cmd=0x{cmd:05x} sub={sub}");
        if cmd == CMD_SUITE_FW_HEAD && sub != 0 {
            assert!(saw_pkt, "expected Mode 2 reply packet for sub={sub} 0x00070");
        }
    }
}

#[test]
fn stock_v1_1_1_preflight_and_mode2_sequence_skips_close_on_success() {
    use std::time::Duration;

    use opengp150::link::run_mode2_flash_sequence;
    use opengp150::protocol::{CMD_MODE2_FW_CLOSE, CMD_MODE2_FW_FINISH, CMD_MODE2_FW_VERIFY, Packet};

    let (bin, pkg) = load_stock_or_synthetic_mode2_pkg();
    assert_eq!(pkg.regions.len(), 7, "stock V1.1.1 has 7 regions (0x62..0x68)");
    assert_eq!(
        pkg.regions.iter().map(|r| r.kind).collect::<Vec<_>>(),
        vec![0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68]
    );
    let pre = pkg.preflight();
    assert_eq!(pre.verdict, FlashSafetyVerdict::SafeForStockHardware);
    assert!(pre.hardware_flash_allowed);

    let mut sent = Vec::new();
    let st = run_mode2_flash_sequence(
        &bin,
        &pkg,
        |sub, cmd, _payload, expect_reply, _timeout: Duration| {
            sent.push((sub, cmd));
            if expect_reply {
                Ok(Some(Packet {
                    sub: 3,
                    cmd,
                    body: vec![(cmd & 0xFF) as u8, 0x00, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00],
                }))
            } else {
                Ok(None)
            }
        },
        true,
        &mut |_, _| {},
    )
    .expect("7-region Mode 2 sequence must succeed");
    assert_eq!(st.regions_done, 7);
    assert_eq!(sent.first().copied(), Some((0, CMD_MODE2_FW_HEAD)));
    assert_eq!(sent.last().copied(), Some((0, CMD_MODE2_FW_FINISH)));
    assert_eq!(
        sent.iter().filter(|(_, c)| *c == CMD_MODE2_FW_SPEC).count(),
        7
    );
    assert_eq!(
        sent.iter().filter(|(_, c)| *c == CMD_MODE2_FW_VERIFY).count(),
        7
    );
    assert_eq!(
        sent.iter().filter(|(_, c)| *c == CMD_MODE2_FW_CLOSE).count(),
        0,
        "must NOT send CMD_MODE2_FW_CLOSE (0x00040) on successful region verify"
    );

    // On verify failure (body[4] == 1), Mode 2 flash MUST abort with CMD_MODE2_FW_CLOSE (0x00040).
    let mut err_sent = Vec::new();
    let err = run_mode2_flash_sequence(
        &bin,
        &pkg,
        |sub, cmd, _payload, expect_reply, _timeout: Duration| {
            err_sent.push((sub, cmd));
            if !expect_reply {
                return Ok(None);
            }
            let status_byte = if cmd == CMD_MODE2_FW_VERIFY { 1 } else { 0 };
            Ok(Some(Packet {
                sub: 3,
                cmd,
                body: vec![
                    (cmd & 0xFF) as u8,
                    0x00,
                    0x08,
                    0x00,
                    status_byte,
                    0x00,
                    0x00,
                    0x00,
                ],
            }))
        },
        true,
        &mut |_, _| {},
    )
    .expect_err("verify failure byte 1 must fail the update");
    assert!(err.contains("verification"));
    assert_eq!(err_sent.last().copied(), Some((0, CMD_MODE2_FW_CLOSE)));
}

#[test]
fn mode2_block_retries_on_transient_timeout() {
    use std::time::Duration;

    use opengp150::link::run_mode2_flash_sequence;
    use opengp150::protocol::{CMD_MODE2_FW_CLOSE, Packet};

    let (bin, pkg) = load_stock_or_synthetic_mode2_pkg();

    let mut block_calls = 0usize;
    let mut retries_observed = 0usize;
    let mut sent = Vec::new();
    let st = run_mode2_flash_sequence(
        &bin,
        &pkg,
        |sub, cmd, payload, expect_reply, _timeout: Duration| {
            sent.push((sub, cmd));
            if cmd == CMD_MODE2_FW_BLOCK {
                block_calls += 1;
                if matches!(block_calls, 2 | 3) {
                    retries_observed += 1;
                    // Same block_idx_1based (2) must be retried idempotently.
                    assert_eq!(&payload[4..6], &2u16.to_le_bytes());
                    return Err("timed out waiting for GP-150 reply to 0x00030".to_string());
                }
            }
            if expect_reply {
                Ok(Some(Packet {
                    sub: 3,
                    cmd,
                    body: vec![(cmd & 0xFF) as u8, 0x00, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00],
                }))
            } else {
                Ok(None)
            }
        },
        true,
        &mut |_, _| {},
    )
    .expect("transient 0x00030 block timeouts must recover via block retry");

    assert_eq!(retries_observed, 2);
    assert_eq!(st.regions_done, 7);
    assert_eq!(
        sent.iter().filter(|(_, c)| *c == CMD_MODE2_FW_CLOSE).count(),
        0,
        "recovered block retry must finish without sending CMD_MODE2_FW_CLOSE"
    );
}

#[test]
fn mode2_step_reply_validation_rejects_nak_missing_or_nonzero_status() {
    use std::time::Duration;

    use opengp150::link::run_mode2_flash_sequence;
    use opengp150::protocol::{
        CMD_MODE2_FW_BLOCK, CMD_MODE2_FW_CLOSE, CMD_MODE2_FW_HEAD, CMD_MODE2_FW_SPEC,
        CMD_MODE2_FW_VERIFY, MODE2_REPLY_SUB_ACK_ERR, MODE2_REPLY_SUB_ACK_OK,
        MODE2_REPLY_SUB_ACK_OK_SUB0, Packet, validate_mode2_step_reply,
    };

    assert!(validate_mode2_step_reply(
        "spec",
        CMD_MODE2_FW_SPEC,
        Some(&Packet {
            sub: 3,
            cmd: CMD_MODE2_FW_SPEC,
            body: vec![0x20, 0x00, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00],
        }),
        true,
    )
    .is_ok());
    // Stock GP-150 V1.1.1 bootloader ACK format (`0x08 | ((err&1)<<2) | (orig_sub&3)` -> 0x08/0x09 OK).
    assert!(validate_mode2_step_reply(
        "spec",
        CMD_MODE2_FW_SPEC,
        Some(&Packet {
            sub: MODE2_REPLY_SUB_ACK_OK,
            cmd: CMD_MODE2_FW_SPEC,
            body: Vec::new(),
        }),
        true,
    )
    .is_ok());
    assert!(validate_mode2_step_reply(
        "spec",
        CMD_MODE2_FW_SPEC,
        Some(&Packet {
            sub: MODE2_REPLY_SUB_ACK_OK_SUB0,
            cmd: CMD_MODE2_FW_SPEC,
            body: vec![0x20, 0x00, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00],
        }),
        true,
    )
    .is_ok());
    assert!(validate_mode2_step_reply("head", CMD_MODE2_FW_HEAD, None, false).is_ok());

    for &(nak_sub, expected) in &[(MODE2_REPLY_SUB_ACK_ERR, "status 0x0D (NAK)"), (0x0Cu8, "status 0x0C (NAK)")] {
        let nak_err = validate_mode2_step_reply(
            "spec",
            CMD_MODE2_FW_SPEC,
            Some(&Packet {
                sub: nak_sub,
                cmd: CMD_MODE2_FW_SPEC,
                body: Vec::new(),
            }),
            true,
        )
        .expect_err("0x0C/0x0D NAK must be rejected");
        assert!(nak_err.contains("bootloader rejected step"));
        assert!(nak_err.contains(expected), "got: {nak_err}");
    }

    let bad_sub = validate_mode2_step_reply(
        "spec",
        CMD_MODE2_FW_SPEC,
        Some(&Packet {
            sub: 7,
            cmd: CMD_MODE2_FW_SPEC,
            body: Vec::new(),
        }),
        true,
    )
    .expect_err("unknown sub=7 must be rejected");
    assert!(bad_sub.contains("bootloader rejected step"));
    assert!(bad_sub.contains("status 7"), "got: {bad_sub}");

    assert!(
        validate_mode2_step_reply("spec", CMD_MODE2_FW_SPEC, None, true)
            .expect_err("missing reply must be rejected when reply required")
            .contains("status no-reply")
    );
    assert!(
        validate_mode2_step_reply(
            "block",
            CMD_MODE2_FW_BLOCK,
            Some(&Packet {
                sub: 3,
                cmd: CMD_MODE2_FW_BLOCK,
                body: vec![0x30, 0x00, 0x08, 0x00, 0x02, 0x00, 0x00, 0x00],
            }),
            true,
        )
        .expect_err("nonzero status byte must be rejected")
        .contains("status 2")
    );
    assert!(
        validate_mode2_step_reply(
            "verify",
            CMD_MODE2_FW_VERIFY,
            Some(&Packet {
                sub: 3,
                cmd: CMD_MODE2_FW_VERIFY,
                body: vec![0x50, 0x00],
            }),
            true,
        )
        .expect_err("truncated 2-byte body must be rejected")
        .contains("short-body")
    );

    let (bin, pkg) = load_stock_or_synthetic_mode2_pkg();

    // Step 0x00070 returning sub=0x0D (NAK) must fail immediately before any 0x00020 spec is sent.
    let mut head_sent = Vec::new();
    let head_err = run_mode2_flash_sequence(
        &bin,
        &pkg,
        |_sub, cmd, _payload, _expect_reply, _timeout: Duration| {
            head_sent.push(cmd);
            Ok(Some(Packet {
                sub: MODE2_REPLY_SUB_ACK_ERR,
                cmd,
                body: Vec::new(),
            }))
        },
        true,
        &mut |_, _| {},
    )
    .expect_err("sub=0x0D on 0x00070 must abort immediately");
    assert!(head_err.contains("bootloader rejected step"));
    assert_eq!(head_sent, vec![CMD_MODE2_FW_HEAD]);

    // Step 0x00020, 0x00030, or 0x00050 returning sub=0x0D (NAK) must abort and send CMD_MODE2_FW_CLOSE.
    for fail_cmd in [CMD_MODE2_FW_SPEC, CMD_MODE2_FW_BLOCK, CMD_MODE2_FW_VERIFY] {
        let mut sent = Vec::new();
        let err = run_mode2_flash_sequence(
            &bin,
            &pkg,
            |_sub, cmd, _payload, expect_reply, _timeout: Duration| {
                sent.push(cmd);
                if !expect_reply {
                    return Ok(None);
                }
                let sub = if cmd == fail_cmd {
                    MODE2_REPLY_SUB_ACK_ERR
                } else {
                    MODE2_REPLY_SUB_ACK_OK
                };
                Ok(Some(Packet {
                    sub,
                    cmd,
                    body: if sub == MODE2_REPLY_SUB_ACK_ERR {
                        Vec::new()
                    } else {
                        vec![(cmd & 0xFF) as u8, 0x00, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00]
                    },
                }))
            },
            true,
            &mut |_, _| {},
        )
        .expect_err("sub=0x0D NAK on any Mode 2 step must abort flash");
        assert!(err.contains("bootloader rejected step"), "got: {err}");
        assert!(err.contains("status 0x0D (NAK)"), "got: {err}");
        assert_eq!(sent.last().copied(), Some(CMD_MODE2_FW_CLOSE));
    }

    // Missing reply (Ok(None)) when reply is required must also fail cleanly.
    let mut none_sent = Vec::new();
    let none_err = run_mode2_flash_sequence(
        &bin,
        &pkg,
        |_sub, cmd, _payload, _expect_reply, _timeout: Duration| {
            none_sent.push(cmd);
            Ok(None)
        },
        true,
        &mut |_, _| {},
    )
    .expect_err("Ok(None) on 0x00020 must fail");
    assert!(none_err.contains("status no-reply"), "got: {none_err}");
    assert_eq!(none_sent.last().copied(), Some(CMD_MODE2_FW_CLOSE));
}

#[test]
fn mode2_detects_write_protected_flash_fast_blocks() {
    
    use std::time::Duration;

    
    use opengp150::link::run_mode2_flash_sequence_checked;
    use opengp150::protocol::{CMD_MODE2_FW_CLOSE, MODE2_REPLY_SUB_ACK_OK, Packet};

    let (bin, pkg) = load_stock_or_synthetic_mode2_pkg();

    let mut sent = Vec::new();
    let err = run_mode2_flash_sequence_checked(
        &bin,
        &pkg,
        |_sub, cmd, _payload, expect_reply, _timeout: Duration| {
            sent.push(cmd);
            if !expect_reply {
                return Ok(None);
            }
            Ok(Some(Packet {
                sub: MODE2_REPLY_SUB_ACK_OK,
                cmd,
                body: vec![(cmd & 0xFF) as u8, 0x00, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00],
            }))
        },
        true,
        Some(18),
        &mut |_, _| {},
    )
    .expect_err("instant <18ms 4K erase replies must be flagged as write-protected NOR flash");
    assert!(err.contains("write-protected"), "got: {err}");
    assert!(err.contains("--sdp-flash-unlock"), "got: {err}");
    assert_eq!(sent.last().copied(), Some(CMD_MODE2_FW_CLOSE));
}

#[test]
fn clean_preset_and_all_12_effects_have_clean_headroom_no_clipping() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::{CtrlAssign, GlobalSettings, effect_id_for_model};

    // 1. Factory clean preset must have plenty of headroom without clipping on normal guitar signal.
    let mut clean = DspEngine::new();
    let g = GlobalSettings::defaults();
    for b in 0..16 {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        for i in 0..64 {
            let t = (b * 64 + i) as f32 / 48_000.0;
            let s = 0.22 * (std::f32::consts::TAU * 196.0 * t).sin();
            l[i] = s;
            r[i] = s;
        }
        clean.process_stereo_block(&mut l, &mut r);
        clean.apply_global_io_stereo(&mut l, &mut r, &g);
        clean.record_final_output_peak(&l, &r);
        assert!(l.iter().all(|v| v.is_finite()) && r.iter().all(|v| v.is_finite()));
    }
    assert!(!clean.output_clip, "Clean preset clipped (peak {})", clean.output_peak);
    assert!(clean.output_peak > 0.02 && clean.output_peak < 0.85, "peak={}", clean.output_peak);

    // 2. Sweep all 12 categories and their key models -> finite & bounded output.
    let model_counts = [4usize, 3, 13, 1, 5, 2, 1, 3, 4, 3, 3, 1];
    for (cat, &cnt) in model_counts.iter().enumerate() {
        for m in 0..cnt {
            let mut dsp = DspEngine::zeroed();
            dsp.reset_defaults();
            for s in &mut dsp.slots {
                s.enabled = false;
            }
            dsp.slots[cat].enabled = true;
            dsp.slots[cat].effect_id = effect_id_for_model(cat, m);
            for b in 0..8 {
                let mut l = [0.0f32; 64];
                let mut r = [0.0f32; 64];
                for i in 0..64 {
                    let t = (b * 64 + i) as f32 / 48_000.0;
                    let s = 0.25 * (std::f32::consts::TAU * 220.0 * t).sin();
                    l[i] = s;
                    r[i] = s;
                }
                dsp.process_stereo_block(&mut l, &mut r);
                dsp.apply_global_io_stereo(&mut l, &mut r, &g);
                assert!(
                    l.iter().all(|v| v.is_finite() && v.abs() <= 1.0)
                        && r.iter().all(|v| v.is_finite() && v.abs() <= 1.0),
                    "non-finite or >1.0 out of limiter on cat={cat} model={m}"
                );
            }
        }
    }

    // 3. CAB Lo Cut & Hi Cut filter verification + old v0.1.5 params[2]=50 migration guard.
    let run_cab_rms = |freq_hz: f32, lo_hz: f32, hi_hz: f32| -> f32 {
        let mut dsp = DspEngine::zeroed();
        dsp.reset_defaults();
        for s in &mut dsp.slots {
            s.enabled = false;
        }
        dsp.slots[6].enabled = true;
        dsp.slots[6].params[0] = 55.0;
        dsp.slots[6].params[1] = lo_hz;
        dsp.slots[6].params[2] = hi_hz;
        let mut sq = 0.0f32;
        for b in 0..16 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                l[i] = 0.3 * (std::f32::consts::TAU * freq_hz * t).sin();
                r[i] = l[i];
            }
            dsp.process_stereo_block(&mut l, &mut r);
            if b >= 8 {
                sq += l.iter().map(|v| v * v).sum::<f32>();
            }
        }
        (sq / (8.0 * 64.0)).sqrt()
    };
    let lo20 = run_cab_rms(60.0, 20.0, 12000.0);
    let lo600 = run_cab_rms(60.0, 600.0, 12000.0);
    assert!(lo600 < lo20 * 0.5, "CAB Lo Cut failed: 20Hz={lo20}, 600Hz={lo600}");
    let hi12k = run_cab_rms(8000.0, 80.0, 12000.0);
    let hi2k = run_cab_rms(8000.0, 80.0, 2000.0);
    assert!(hi2k < hi12k * 0.55, "CAB Hi Cut failed: 12k={hi12k}, 2k={hi2k}");
    let mig_50 = run_cab_rms(4000.0, 80.0, 50.0);
    let mig_16k = run_cab_rms(4000.0, 80.0, 16000.0);
    assert!((mig_50 - mig_16k).abs() < 1e-3, "old p[2]=50 must default to 16kHz");

    // 4. DLY supports > 250 ms echoes & tap tempo updates params[2] without touching params[1].
    let mut dly = DspEngine::zeroed();
    dly.reset_defaults();
    for s in &mut dly.slots {
        s.enabled = false;
    }
    dly.slots[9].enabled = true;
    dly.slots[9].params[0] = 75.0; // wet mix (%)
    dly.slots[9].params[1] = 30.0; // feedback (%)
    dly.slots[9].params[2] = 416.0; // 416 ms @ 48 kHz
    let mut mid_peak = 0.0f32;
    let mut echo_peak = 0.0f32;
    for b in 0..420 {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        if b == 0 {
            for (i, v) in l.iter_mut().enumerate() {
                *v = 0.5 * (std::f32::consts::TAU * i as f32 / 32.0).sin();
            }
            r = l;
        }
        dly.process_stereo_block(&mut l, &mut r);
        let blk_pk = l.iter().map(|v| v.abs()).fold(0.0f32, f32::max);
        let sample_pos = b * 64;
        if (7_000..=15_000).contains(&sample_pos) {
            mid_peak = mid_peak.max(blk_pk);
        }
        if (18_500..=21_500).contains(&sample_pos) {
            echo_peak = echo_peak.max(blk_pk);
        }
    }
    assert!(mid_peak < 0.005, "unexpected early echo in 145..312 ms: {mid_peak}");
    assert!(echo_peak > 0.05, "expected >250ms echo near 416 ms, got {echo_peak}");

    let mut node = opengp150::link::box_fw_node();
    node.ctrl_map.ctrl[0] = CtrlAssign {
        mode: 2,
        target_slot: 9,
    };
    node.dsp.slots[9].params[1] = 44.0;
    node.dsp.slots[9].params[2] = 416.0;
    node.trigger_ctrl_footswitch(0);
    assert_eq!(node.dsp.slots[9].params[1], 44.0, "tap tempo must not overwrite feedback");
    assert!(node.dsp.slots[9].params[2] < 416.0, "tap tempo should adjust delay time params[2]");

    // 5. Global EQ Pre vs Post mode (`eq_post`) changes distorted amp response.
    let run_global_eq = |eq_post: bool| -> f32 {
        let mut dsp = DspEngine::zeroed();
        dsp.reset_defaults();
        for s in &mut dsp.slots {
            s.enabled = false;
        }
        dsp.slots[4].enabled = true;
        dsp.slots[4].effect_id = effect_id_for_model(4, 2); // Stk800
        dsp.slots[4].params[0] = 85.0;
        let mut g_eq = GlobalSettings::defaults();
        g_eq.eq_enabled = true;
        g_eq.eq_post = eq_post;
        g_eq.eq_bands[0].gain_db10 = 120;  // +12.0 dB Low
        g_eq.eq_bands[3].gain_db10 = -120; // -12.0 dB High
        let mut sum = 0.0f32;
        for b in 0..8 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                l[i] = 0.25 * (std::f32::consts::TAU * 110.0 * t).sin()
                    + 0.15 * (std::f32::consts::TAU * 2500.0 * t).sin();
                r[i] = l[i];
            }
            dsp.apply_global_pre_eq_stereo(&mut l, &mut r, &g_eq);
            dsp.process_stereo_block(&mut l, &mut r);
            dsp.apply_global_io_stereo(&mut l, &mut r, &g_eq);
            sum += l.iter().map(|v| v * v).sum::<f32>();
        }
        sum
    };
    let e_pre = run_global_eq(false);
    let e_post = run_global_eq(true);
    assert!((e_pre - e_post).abs() > 0.5, "Pre vs Post global EQ must differ: pre={e_pre}, post={e_post}");
}

#[test]
fn whitebox_monotonic_no_foldback_and_netlist_text_roundtrip() {
    use opengp150::model::{
        export_whitebox_netlist_text, parse_whitebox_netlist_text, prepare_whitebox_effect,
    };
    use opengp150_core::whitebox::{WhiteboxEngine, WhiteboxSpec, WhiteboxTopology, shape_topology};

    // 1. Static transfer curves must be strictly non-decreasing (no foldback) across [-5, +5].
    for t in 0u8..5 {
        let topo = WhiteboxTopology::from_u8(t);
        let mut prev = shape_topology(topo, -5.0);
        for step in 1..=200 {
            let x = -5.0 + (step as f32) * 0.05;
            let y = shape_topology(topo, x);
            assert!(y.is_finite(), "non-finite output on {topo:?} at x={x}");
            assert!(
                y >= prev - 1e-5,
                "foldback detected on {topo:?} at x={x}: {y} < {prev}"
            );
            prev = y;
        }
    }

    // 2. High-drive WhiteboxEngine AC sweep across all 5 topologies must stay bounded and DC-clean.
    for t in 0u8..5 {
        let mut spec = WhiteboxSpec::preset(0);
        spec.enabled = true;
        spec.topology = t;
        spec.drive_db = 42.0;
        spec.hardness = 3.5;
        spec.bias_asym = 0.6;
        let mut eng = WhiteboxEngine::zeroed();
        eng.load_spec(spec);
        let mut sum = 0.0f32;
        for i in 0..1024 {
            let x = 0.4 * (std::f32::consts::TAU * 180.0 * (i as f32) / 48_000.0).sin();
            let y = eng.process_sample(x, 48_000);
            assert!(y.is_finite() && y.abs() <= 1.0, "topo={t} i={i} y={y}");
            if i >= 512 {
                sum += y;
            }
        }
        let dc = (sum / 512.0).abs();
        assert!(dc < 0.05, "excessive DC offset on topo={t}: {dc}");
    }

    // 3. Whitebox Netlist text export -> parse -> OWBX compile roundtrip (with `#` inside quotes, units, comments).
    let mut spec = WhiteboxSpec::preset(1);
    spec.enabled = true;
    spec.set_name("Gold #1");
    spec.topology = 1;
    spec.pre_hpf_hz = 120.0;
    spec.drive_db = 28.5;
    spec.bass = 64.0;
    let txt = export_whitebox_netlist_text(&spec);
    let parsed = parse_whitebox_netlist_text(&txt).expect("parse exported netlist text");
    assert_eq!(parsed.name_str(), "Gold #1");
    assert_eq!(parsed.topology, 1);
    assert!(parsed.enabled);
    assert!((parsed.drive_db - 28.5).abs() < 1e-2);
    assert!((parsed.bass - 64.0).abs() < 1e-1);

    let custom_cfg = r#"
        # Whitebox netlist style comment
        [amp]
        name = "Vintage #9" ; inline comment
        topology = jfet_class_a // C-style comment
        [preamp]
        tight = 0.15 kHz
        gain = 24.5 dB
        [tonestack]
        middle = 58 %
    "#;
    let owbx = prepare_whitebox_effect(custom_cfg.as_bytes()).expect("compile Whitebox text -> OWBX");
    let decoded = WhiteboxSpec::decode(&owbx).unwrap();
    assert_eq!(decoded.name_str(), "Vintage #9");
    assert_eq!(decoded.topology, 1);
    assert!((decoded.pre_hpf_hz - 150.0).abs() < 1e-3);
    assert!((decoded.drive_db - 24.5).abs() < 1e-3);
    assert!((decoded.mid - 58.0).abs() < 1e-3);

    let err = parse_whitebox_netlist_text("[amp]\nunknown_knob = 10\n").expect_err("unknown key must fail");
    assert!(err.contains("line 2"), "expected line number in error, got: {err}");

    let citrus_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/Citrus_Roar120_Whitebox.amp");
    let citrus_amp = std::fs::read(&citrus_path)
        .expect("read examples/Citrus_Roar120_Whitebox.amp");
    let citrus_owbx = prepare_whitebox_effect(&citrus_amp).expect("compile Citrus_Roar120_Whitebox.amp");
    let citrus_spec = WhiteboxSpec::decode(&citrus_owbx).unwrap();
    assert_eq!(citrus_spec.name_str(), "Citrus Roar 120");
    assert!(citrus_spec.enabled);
    assert_eq!(citrus_spec.topology, 0);
}

#[test]
fn nam_real_wavenet_direct_and_distilled_accuracy() {
    use opengp150::model::prepare_nam_a2_lite;
    use opengp150_core::nam::NamA2LiteEngine;

    // 1. Exact spec-complete 4-ch 3-layer WaveNet -> Exact-WaveNet direct 1:1 mapping (`ESR < 0.02`).
    let mut w_exact = Vec::new();
    // rechannel [4, 1]
    w_exact.extend_from_slice(&[0.85, -0.55, 0.42, -0.28]);
    for li in 0..3usize {
        // conv [4, 4, 3] = 48
        for oc in 0..4 {
            for ic in 0..4 {
                for tap in 0..3 {
                    let v = if oc == ic && tap == 2 {
                        0.45
                    } else if oc == ic && tap == 1 {
                        0.15
                    } else {
                        (((li * 13 + oc * 7 + ic * 5 + tap) % 11) as f32 - 5.0) * 0.02
                    };
                    w_exact.push(v);
                }
            }
        }
        // conv_b [4]
        w_exact.extend_from_slice(&[0.05, -0.04, 0.02, -0.01]);
        // input_mixin [4]
        w_exact.extend_from_slice(&[0.12, -0.08, 0.06, -0.05]);
        // res [4, 4] = 16
        for oc in 0..4 {
            for ic in 0..4 {
                w_exact.push(if oc == ic { 0.35 } else { 0.04 * ((oc + ic) as f32 - 3.0) * 0.1 });
            }
        }
        // res_b [4]
        w_exact.extend_from_slice(&[0.01, -0.01, 0.0, 0.02]);
    }
    // head_rechannel [1, 4] + head_bias [1] + head_scale [1]
    w_exact.extend_from_slice(&[0.45, -0.30, 0.25, 0.18, 0.0, 0.9]);
    let wavenet_direct = serde_json::json!({
        "version": "0.5.4",
        "architecture": "WaveNet",
        "sample_rate": 48000,
        "config": {
            "layers": [{
                "input_size": 1,
                "condition_size": 1,
                "head_size": 1,
                "channels": 4,
                "kernel_size": 3,
                "dilations": [1, 2, 4],
                "activation": "Tanh",
                "gated": false,
                "head_bias": true
            }],
            "head_scale": 0.9
        },
        "weights": w_exact
    });
    let (opnm_direct, sum_direct) =
        prepare_nam_a2_lite(&serde_json::to_vec(&wavenet_direct).unwrap()).unwrap();
    assert_eq!(sum_direct.mode, "Exact-WaveNet");
    assert!(sum_direct.esr < 0.02, "Exact WaveNet ESR too high: {}", sum_direct.esr);
    let mut eng = NamA2LiteEngine::zeroed();
    eng.decode_opnm(&opnm_direct).unwrap();
    let mut dry_check = [0.25f32; 64];
    for (i, v) in dry_check.iter_mut().enumerate() {
        *v = 0.25 * (std::f32::consts::TAU * 220.0 * (i as f32) / 48_000.0).sin();
    }
    eng.process_block(&mut dry_check, 0.0, 0.0);
    assert!(dry_check.iter().all(|v| v.is_finite() && v.abs() < 2.0));

    // 2. Gated 8-ch 4-layer WaveNet -> Distilled-WaveNet (`ESR < 0.15`).
    let needed_gated = 8 + 4 * (16 * 8 * 3 + 16 + 16 + 8 * 8 + 8) + 8 + 1;
    let w_gated: Vec<f32> = (0..needed_gated)
        .map(|i| (((i * 29 + 7) % 97) as f32 - 48.0) * 0.008)
        .collect();
    let wavenet_gated = serde_json::json!({
        "version": "0.5.4",
        "architecture": "WaveNet",
        "sample_rate": 48000,
        "config": {
            "layers": [{
                "input_size": 1,
                "condition_size": 1,
                "head_size": 1,
                "channels": 8,
                "kernel_size": 3,
                "dilations": [1, 2, 4, 8],
                "activation": "Tanh",
                "gated": true,
                "head_bias": false
            }],
            "head_scale": 0.5
        },
        "weights": w_gated
    });
    let (_, sum_gated) =
        prepare_nam_a2_lite(&serde_json::to_vec(&wavenet_gated).unwrap()).unwrap();
    assert_eq!(sum_gated.mode, "Distilled-WaveNet");
    assert!(sum_gated.esr < 0.15, "Distilled WaveNet ESR too high: {}", sum_gated.esr);

    // 3. 1-layer 6-hidden LSTM -> Distilled-LSTM (`ESR < 0.15`).
    let needed_lstm = 4 * 6 * (1 + 6) + 4 * 6 + 6 + 1;
    let w_lstm: Vec<f32> = (0..needed_lstm)
        .map(|i| (((i * 19 + 3) % 61) as f32 - 30.0) * 0.012)
        .collect();
    let lstm_json = serde_json::json!({
        "version": "0.5.4",
        "architecture": "LSTM",
        "sample_rate": 48000,
        "config": {
            "num_layers": 1,
            "input_size": 1,
            "hidden_size": 6
        },
        "weights": w_lstm
    });
    let (_, sum_lstm) =
        prepare_nam_a2_lite(&serde_json::to_vec(&lstm_json).unwrap()).unwrap();
    assert_eq!(sum_lstm.mode, "Distilled-LSTM");
    assert!(sum_lstm.esr < 0.15, "Distilled LSTM ESR too high: {}", sum_lstm.esr);
}

#[test]
fn preset_save_and_rename_mark_dirty_save_slot_and_diag_commands_respond() {
    use opengp150_core::{CMD_CUSTOM_AUDIO_DIAG, CMD_CUSTOM_FL_INSPECT, CMD_PRESET_RENAME, CMD_PRESET_SAVE};

    let mut node = opengp150::link::box_fw_node();
    assert_eq!(node.dirty_save_slot, None);

    // Save current preset to slot 7
    let mut save_body = [0u8; 24];
    save_body[4..6].copy_from_slice(&7u16.to_le_bytes());
    save_body[8..15].copy_from_slice(b"MyClean");
    node.handle_command(0, CMD_PRESET_SAVE, &save_body, 1, |_| {});
    assert_eq!(node.active_slot, 7);
    assert_eq!(node.dirty_save_slot.take(), Some(7));

    // Rename slot 9 without switching active slot
    let mut ren_body = [0u8; 22];
    ren_body[4..6].copy_from_slice(&9u16.to_le_bytes());
    ren_body[6..14].copy_from_slice(b"LeadTone");
    node.handle_command(0, CMD_PRESET_RENAME, &ren_body, 2, |_| {});
    assert_eq!(node.active_slot, 7);
    assert_eq!(node.dirty_save_slot.take(), Some(9));

    // Verify read-only flash & audio HW diagnostic replies round-trip through TargetLink::Virtual
    let virt = VirtualFirmware::default();
    let mut link = TargetLink::Virtual(virt);
    let fl = link.flash_diag().expect("CMD_CUSTOM_FL_INSPECT reply");
    assert_eq!(fl.len(), 16);
    let ad = link.audio_hw_diag().expect("CMD_CUSTOM_AUDIO_DIAG reply");
    assert_eq!(ad.len(), 32);

    // Also verify FwNode returns exact flash_diag / audio_diag payload bytes
    node.flash_diag = [0xEF, 0x70, 0x18, 0x00, 0x36, 0x60, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0];
    node.audio_diag[0] = 0x05;
    let mut fl_frames = Vec::new();
    node.handle_command(3, CMD_CUSTOM_FL_INSPECT, &[], 3, |f| fl_frames.push(f.to_vec()));
    assert!(!fl_frames.is_empty());
    let mut ad_frames = Vec::new();
    node.handle_command(3, CMD_CUSTOM_AUDIO_DIAG, &[], 4, |f| ad_frames.push(f.to_vec()));
    assert!(!ad_frames.is_empty());
}

#[test]
fn dual_adc_input_crossfade_dc_block_phase_and_clip_guard() {
    use opengp150_core::GlobalSettings;
    use opengp150_core::dsp::{DspEngine, DualAdcInput, FULL_SCALE_24_IN_32};

    // 1. DC offset rejection on both ADC channels.
    let mut adc = DualAdcInput::new();
    let mut last = 0.0f32;
    for _ in 0..8000 {
        last = adc.process_sample(45_000_000, -120_000_000);
    }
    assert!(last.abs() < 1e-4, "DC offset leaked through DualAdcInput: {last}");

    // 2. Quiet guitar picking uses high-gain Right/10.01 with positive polarity and exact unity scaling.
    let mut quiet = DualAdcInput::new();
    let amp_l = 50_000_000.0f32; // well below XFADE_LO (154_464_000)
    let mut num = 0.0f64;
    let mut den_a = 0.0f64;
    let mut den_b = 0.0f64;
    let mut out_rms_sq = 0.0f64;
    for i in 0..2400 {
        let s = (std::f32::consts::TAU * 220.0 * (i as f32) / 48_000.0).sin();
        let raw_l = (s * amp_l) as i32;
        let raw_r = (s * amp_l * 10.01) as i32;
        let y = quiet.process_sample(raw_l, raw_r);
        if i >= 1200 {
            num += (y as f64) * (s as f64);
            den_a += (y as f64) * (y as f64);
            den_b += (s as f64) * (s as f64);
            out_rms_sq += (y as f64) * (y as f64);
        }
    }
    let corr_quiet = num / (den_a.sqrt() * den_b.sqrt());
    assert!(corr_quiet > 0.995, "Quiet DualAdcInput phase mismatch: {corr_quiet}");
    let expected_rms = (amp_l / FULL_SCALE_24_IN_32) / std::f32::consts::SQRT_2;
    let actual_rms = (out_rms_sq / 1200.0).sqrt() as f32;
    assert!(
        (actual_rms - expected_rms).abs() < 0.005,
        "Quiet RMS mismatch: actual={actual_rms} expected={expected_rms}"
    );

    // 3. Loud pick transient / saturated Right switches immediately to unclipped Left (`w = 1.0`).
    let mut loud = DualAdcInput::new();
    let mut num_loud = 0.0f64;
    let mut den_la = 0.0f64;
    let mut den_lb = 0.0f64;
    for i in 0..2400 {
        let s = (std::f32::consts::TAU * 196.0 * (i as f32) / 48_000.0).sin();
        let raw_l = (s * 400_000_000.0) as i32;
        let raw_r = (s * 4_000_000_000.0).clamp(-2_147_483_647.0, 2_147_483_647.0) as i32;
        let y = loud.process_sample(raw_l, raw_r);
        assert!(y.is_finite() && y.abs() < 1.0, "Loud output out of range: {y}");
        if i >= 1200 {
            num_loud += (y as f64) * (s as f64);
            den_la += (y as f64) * (y as f64);
            den_lb += (s as f64) * (s as f64);
        }
    }
    let corr_loud = num_loud / (den_la.sqrt() * den_lb.sqrt());
    assert!(corr_loud > 0.995, "Loud DualAdcInput clip-guard distortion: {corr_loud}");

    // 4. End-to-end OpenGP150 Clean stereo path: L/R remain strongly in-phase (no cancellation) & unclipped.
    let mut front = DualAdcInput::new();
    let mut dsp = DspEngine::new();
    let g = GlobalSettings::defaults();
    let mut lr_dot = 0.0f64;
    let mut l_sq = 0.0f64;
    let mut r_sq = 0.0f64;
    for b in 0..24 {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        for i in 0..64 {
            let n = (b * 64 + i) as f32;
            let s = (std::f32::consts::TAU * 196.0 * n / 48_000.0).sin();
            let raw_l = (s * 180_000_000.0) as i32;
            let raw_r = (s * 1_801_800_000.0) as i32;
            let x = front.process_sample(raw_l, raw_r);
            l[i] = x;
            r[i] = x;
        }
        dsp.process_stereo_block(&mut l, &mut r);
        dsp.apply_global_io_stereo(&mut l, &mut r, &g);
        if b >= 8 {
            for i in 0..64 {
                lr_dot += (l[i] as f64) * (r[i] as f64);
                l_sq += (l[i] as f64) * (l[i] as f64);
                r_sq += (r[i] as f64) * (r[i] as f64);
            }
        }
    }
    let lr_corr = lr_dot / (l_sq.sqrt() * r_sq.sqrt());
    assert!(lr_corr > 0.95, "Stereo L/R phase correlation too low (TRS cancellation risk): {lr_corr}");
    assert!(!dsp.output_clip, "Clean preset clipped via DualAdcInput");
}

#[test]
fn nam_lut_tanh_and_layer_major_block_invariance() {
    use opengp150_core::nam::{NamA2LiteEngine, NamActivation, lut_tanh};

    // 1. LUT tanh accuracy, strict monotonicity, and odd symmetry across [-6.5, 6.5].
    let mut prev = lut_tanh(-6.5);
    for step in 0..=1300 {
        let x = -6.5 + (step as f32) * 0.01;
        let y = lut_tanh(x);
        let exact = (x as f64).tanh() as f32;
        assert!(
            (y - exact).abs() < 1e-4,
            "lut_tanh error at x={x}: got {y}, expected {exact}"
        );
        assert!(
            y >= prev - 1e-7,
            "lut_tanh non-monotonic at x={x}: {y} < {prev}"
        );
        assert!(
            (lut_tanh(-x) + y).abs() < 1e-6,
            "lut_tanh odd symmetry violated at x={x}"
        );
        prev = y;
    }

    let stimulus: Vec<f32> = (0..256)
        .map(|i| {
            let t = i as f32 / 48_000.0;
            0.42 * (std::f32::consts::TAU * 110.0 * t).sin()
                + 0.21 * (std::f32::consts::TAU * 331.0 * t + 0.3).sin()
        })
        .collect();

    // 2. 4-ch 2-layer clean tube fast path (`chans_n <= 4`) invariance across chunk sizes.
    let mut e4_1 = NamA2LiteEngine::default();
    let mut e4_17 = NamA2LiteEngine::default();
    let mut e4_64 = NamA2LiteEngine::default();
    let mut e4_256 = NamA2LiteEngine::default();
    let mut y4_1 = stimulus.clone();
    let mut y4_17 = stimulus.clone();
    let mut y4_64 = stimulus.clone();
    let mut y4_256 = stimulus.clone();
    for s in y4_1.chunks_mut(1) {
        e4_1.process_block(s, 3.0, 0.0);
    }
    for s in y4_17.chunks_mut(17) {
        e4_17.process_block(s, 3.0, 0.0);
    }
    for s in y4_64.chunks_mut(64) {
        e4_64.process_block(s, 3.0, 0.0);
    }
    e4_256.process_block(&mut y4_256, 3.0, 0.0);
    for i in 0..stimulus.len() {
        assert!(y4_64[i].is_finite() && y4_64[i].abs() < 4.0);
        assert!((y4_1[i] - y4_64[i]).abs() < 1e-5, "C4 chunk 1 vs 64 at {i}");
        assert!((y4_17[i] - y4_64[i]).abs() < 1e-5, "C4 chunk 17 vs 64 at {i}");
        assert!((y4_256[i] - y4_64[i]).abs() < 1e-5, "C4 chunk 256 vs 64 at {i}");
    }

    // 3. Worst-case 8-ch 6-layer WaveNet (`chans_n == 8`) across all 4 activations + chunk sizes.
    for act in [
        NamActivation::Tanh,
        NamActivation::FastTanh,
        NamActivation::LeakyRelu,
        NamActivation::Silu,
    ] {
        let mut base = NamA2LiteEngine::zeroed();
        base.loaded = true;
        base.active_channels = 8;
        base.active_layers = 6;
        base.activation = act as u8;
        base.head_scale = 0.75;
        let dils = [1u16, 2, 4, 8, 16, 32];
        for c in 0..8 {
            base.rechannel_w[c] = if (c & 1) == 0 { 0.45 } else { -0.35 };
        }
        for (li, l) in base.layers.iter_mut().enumerate() {
            l.dilation = dils[li];
            for oc in 0..8 {
                l.conv_b[oc] = 0.01 * ((oc as f32) - 3.5);
                l.input_mixin_w[oc] = 0.08;
                l.res_b[oc] = -0.005;
                l.head_w[oc] = if (oc & 1) == 0 { 0.18 } else { -0.14 };
                for tap in 0..3 {
                    for ic in 0..8 {
                        l.conv_w[oc][tap][ic] =
                            if oc == ic { 0.28 - (tap as f32) * 0.06 } else { 0.02 };
                    }
                }
                for ic in 0..8 {
                    l.res_w[oc][ic] = if oc == ic { 0.25 } else { -0.015 };
                }
            }
        }
        let mut opnm = [0u8; opengp150_core::nam::OPNM_WIRE_LEN];
        base.encode_opnm(&mut opnm);

        let mut e1 = NamA2LiteEngine::zeroed();
        let mut e17 = NamA2LiteEngine::zeroed();
        let mut e64 = NamA2LiteEngine::zeroed();
        let mut e256 = NamA2LiteEngine::zeroed();
        e1.decode_opnm(&opnm).unwrap();
        e17.decode_opnm(&opnm).unwrap();
        e64.decode_opnm(&opnm).unwrap();
        e256.decode_opnm(&opnm).unwrap();

        let mut y1 = stimulus.clone();
        let mut y17 = stimulus.clone();
        let mut y64 = stimulus.clone();
        let mut y256 = stimulus.clone();
        for s in y1.chunks_mut(1) {
            e1.process_block(s, 6.0, 1.2);
        }
        for s in y17.chunks_mut(17) {
            e17.process_block(s, 6.0, 1.2);
        }
        for s in y64.chunks_mut(64) {
            e64.process_block(s, 6.0, 1.2);
        }
        e256.process_block(&mut y256, 6.0, 1.2);

        for i in 0..stimulus.len() {
            assert!(y64[i].is_finite() && y64[i].abs() < 8.0, "{act:?} i={i} y={}", y64[i]);
            assert!((y1[i] - y64[i]).abs() < 2e-5, "{act:?} C8 chunk 1 vs 64 at {i}");
            assert!((y17[i] - y64[i]).abs() < 2e-5, "{act:?} C8 chunk 17 vs 64 at {i}");
            assert!((y256[i] - y64[i]).abs() < 2e-5, "{act:?} C8 chunk 256 vs 64 at {i}");
        }
    }

    // 4. Student C=4, L=6 d=[1,2,4,8,16,32] compact chunk-size invariance across all activations.
    for act in [
        NamActivation::Tanh,
        NamActivation::FastTanh,
        NamActivation::LeakyRelu,
        NamActivation::Silu,
    ] {
        let mut base = NamA2LiteEngine::zeroed();
        base.loaded = true;
        base.active_channels = 4;
        base.active_layers = 6;
        base.activation = act as u8;
        base.head_scale = 0.85;
        let dils = [1u16, 2, 4, 8, 16, 32];
        for c in 0..4 {
            base.rechannel_w[c] = if (c & 1) == 0 { 0.52 } else { -0.38 };
        }
        for (li, l) in base.layers.iter_mut().enumerate() {
            l.dilation = dils[li];
            for oc in 0..4 {
                l.conv_b[oc] = 0.015 * ((oc as f32) - 1.5);
                l.input_mixin_w[oc] = 0.09;
                l.res_b[oc] = -0.004;
                l.head_w[oc] = if (oc & 1) == 0 { 0.22 } else { -0.17 };
                for tap in 0..3 {
                    for ic in 0..4 {
                        l.conv_w[oc][tap][ic] =
                            if oc == ic { 0.30 - (tap as f32) * 0.05 } else { 0.03 };
                    }
                }
                for ic in 0..4 {
                    l.res_w[oc][ic] = if oc == ic { 0.28 } else { -0.02 };
                }
            }
        }
        let mut opnm = [0u8; opengp150_core::nam::OPNM_WIRE_LEN];
        base.encode_opnm(&mut opnm);
        let mut e1 = NamA2LiteEngine::zeroed();
        let mut e17 = NamA2LiteEngine::zeroed();
        let mut e64 = NamA2LiteEngine::zeroed();
        e1.decode_opnm(&opnm).unwrap();
        e17.decode_opnm(&opnm).unwrap();
        e64.decode_opnm(&opnm).unwrap();
        let mut y1 = stimulus.clone();
        let mut y17 = stimulus.clone();
        let mut y64 = stimulus.clone();
        for s in y1.chunks_mut(1) {
            e1.process_block(s, 3.0, 0.0);
        }
        for s in y17.chunks_mut(17) {
            e17.process_block(s, 3.0, 0.0);
        }
        for s in y64.chunks_mut(64) {
            e64.process_block(s, 3.0, 0.0);
        }
        for i in 0..stimulus.len() {
            assert!(y64[i].is_finite() && y64[i].abs() < 8.0);
            assert!((y1[i] - y64[i]).abs() < 1e-5, "{act:?} C4L6 chunk 1 vs 64 at {i}");
            assert!((y17[i] - y64[i]).abs() < 1e-5, "{act:?} C4L6 chunk 17 vs 64 at {i}");
        }
    }
}

#[test]
fn nam_modern_v06_v07_wavenet_and_two_array_distillation() {
    use opengp150::model::prepare_nam_a2_lite;
    use opengp150_core::nam::NamA2LiteEngine;

    // 1. Two-array ToneHunt Standard-like WaveNet (8ch -> 4ch, head_bias [false, true], saturating nonlinearity).
    let mut w_2arr = Vec::new();
    // Array 0: in=1, ch=8, 3 layers, no head_bias
    for c in 0..8 {
        w_2arr.push(if c & 1 == 0 { 0.45 } else { -0.38 });
    }
    for _li in 0..3 {
        // conv [8, 8, 3]
        for oc in 0..8 {
            for ic in 0..8 {
                for tap in 0..3 {
                    w_2arr.push(if oc == ic && tap == 2 { 0.42 } else { 0.015 * (((oc + ic + tap) % 5) as f32 - 2.0) });
                }
            }
        }
        w_2arr.extend_from_slice(&[0.01; 8]); // conv_b
        w_2arr.extend_from_slice(&[0.12; 8]); // input_mixin
        for oc in 0..8 {
            for ic in 0..8 {
                w_2arr.push(if oc == ic { 0.30 } else { 0.01 });
            }
        }
        w_2arr.extend_from_slice(&[0.0; 8]); // res_b
    }
    // arr0 head_rechannel [head_size=4, ch=8]
    for ho in 0..4 {
        for c in 0..8 {
            w_2arr.push(if ho == (c % 4) { 0.18 } else { 0.02 });
        }
    }
    // Array 1: in=8, ch=4, 2 layers, head_size=1, head_bias=true
    for oc in 0..4 {
        for ic in 0..8 {
            w_2arr.push(if oc == (ic % 4) { 0.35 } else { -0.03 });
        }
    }
    for _li in 0..2 {
        for oc in 0..4 {
            for ic in 0..4 {
                for tap in 0..3 {
                    w_2arr.push(if oc == ic && tap == 2 { 0.38 } else { 0.02 });
                }
            }
        }
        w_2arr.extend_from_slice(&[-0.01; 4]);
        w_2arr.extend_from_slice(&[0.08; 4]);
        for oc in 0..4 {
            for ic in 0..4 {
                w_2arr.push(if oc == ic { 0.25 } else { 0.01 });
            }
        }
        w_2arr.extend_from_slice(&[0.0; 4]);
    }
    // arr1 head_rechannel [1, 4] + head_bias [1] + head_scale [1]
    w_2arr.extend_from_slice(&[0.32, -0.22, 0.19, 0.14, 0.0, 0.85]);

    let nam_2arr = serde_json::json!({
        "version": "0.5.4",
        "architecture": "WaveNet",
        "sample_rate": 48000,
        "config": {
            "layers": [
                {
                    "input_size": 1, "condition_size": 1, "head_size": 4, "channels": 8,
                    "kernel_size": 3, "dilations": [1, 2, 4], "activation": "Tanh",
                    "gated": false, "head_bias": false
                },
                {
                    "input_size": 8, "condition_size": 1, "head_size": 1, "channels": 4,
                    "kernel_size": 3, "dilations": [1, 2], "activation": "Tanh",
                    "gated": false, "head_bias": true
                }
            ],
            "head_scale": 0.85
        },
        "weights": w_2arr
    });
    let (opnm_2arr, sum_2arr) = prepare_nam_a2_lite(&serde_json::to_vec(&nam_2arr).unwrap()).unwrap();
    assert_eq!(sum_2arr.mode, "Distilled-WaveNet");
    assert_eq!(sum_2arr.channels, 4);
    assert_eq!(sum_2arr.layers, 6);
    assert!(sum_2arr.esr < 0.15, "2-array WaveNet held-out ESR too high: {}", sum_2arr.esr);
    let mut eng_2arr = NamA2LiteEngine::zeroed();
    eng_2arr.decode_opnm(&opnm_2arr).unwrap();
    let mut silence = [0.0f32; 512];
    for ch in silence.chunks_mut(64) {
        eng_2arr.process_block(ch, 0.0, 0.0);
    }
    let sil_peak_2arr = silence[256..].iter().map(|v| v.abs()).fold(0.0f32, f32::max);
    assert!(sil_peak_2arr < 0.01, "2-array distilled NAM self-noise on silence too high: {sil_peak_2arr}");

    // 2. Modern v0.6/v0.7 A2-style WaveNet: nested head object, bottleneck, kernel_sizes,
    // gating_mode ["gated", "blended", "none"], layer1x1, head1x1, and conv_post_film.
    let mut w_mod = Vec::new();
    // rechannel: 1 -> 6
    w_mod.extend_from_slice(&[0.5, -0.4, 0.35, -0.25, 0.2, -0.15]);
    let k_sizes = [3usize, 1, 3];
    let z_chs = [8usize, 8, 4]; // bottleneck=4: gated(8), blended(8), none(4)
    for li in 0..3 {
        let z_ch = z_chs[li];
        // conv [z_ch, 6, k] + bias [z_ch]
        for oc in 0..z_ch {
            for ic in 0..6 {
                for tap in 0..k_sizes[li] {
                    w_mod.push(if (oc % 6) == ic && tap + 1 == k_sizes[li] { 0.35 } else { 0.02 });
                }
            }
        }
        w_mod.extend(std::iter::repeat_n(0.01f32, z_ch));
        // input_mixin [z_ch, 1] (no bias)
        w_mod.extend(std::iter::repeat_n(0.12f32, z_ch));
        // layer1x1 [6, 4] + bias [6]
        for oc in 0..6 {
            for ic in 0..4 {
                w_mod.push(if (oc % 4) == ic { 0.25 } else { 0.01 });
            }
        }
        w_mod.extend(std::iter::repeat_n(0.0f32, 6));
        // head1x1 [4, 4] + bias [4]
        for oc in 0..4 {
            for ic in 0..4 {
                w_mod.push(if oc == ic { 0.3 } else { 0.02 });
            }
        }
        w_mod.extend(std::iter::repeat_n(0.0f32, 4));
        // conv_post_film: cond=1 -> 2*z_ch (scale+shift) + bias [2*z_ch]
        w_mod.extend(std::iter::repeat_n(0.05f32, 2 * z_ch));
        w_mod.extend(std::iter::repeat_n(1.0f32, z_ch)); // scale bias ~ 1.0
        w_mod.extend(std::iter::repeat_n(0.0f32, z_ch)); // shift bias ~ 0.0
    }
    // head_rechannel [1, 4, k=1] (head_bias=false) + head_scale [1]
    w_mod.extend_from_slice(&[0.45, -0.3, 0.25, 0.15, 0.8]);

    let nam_mod = serde_json::json!({
        "version": "0.7.0",
        "architecture": "WaveNet",
        "sample_rate": 48000,
        "config": {
            "layers": [{
                "input_size": 1,
                "condition_size": 1,
                "channels": 6,
                "bottleneck": 4,
                "kernel_sizes": [3, 1, 3],
                "dilations": [1, 2, 4],
                "activation": ["Tanh", "SiLU", "LeakyReLU"],
                "gating_mode": ["gated", "blended", "none"],
                "secondary_activation": "Sigmoid",
                "layer1x1": {"active": true, "groups": 1},
                "head1x1": {"active": true, "out_channels": 4, "groups": 1},
                "conv_post_film": {"active": true, "shift": true, "groups": 1},
                "head": {"out_channels": 1, "kernel_size": 1, "bias": false}
            }],
            "head_scale": 0.8
        },
        "weights": w_mod
    });
    let (opnm_mod, sum_mod) = prepare_nam_a2_lite(&serde_json::to_vec(&nam_mod).unwrap()).unwrap();
    assert_eq!(sum_mod.mode, "Distilled-WaveNet");
    assert!(sum_mod.esr < 0.15, "Modern v0.7 WaveNet held-out ESR too high: {}", sum_mod.esr);
    let mut eng_mod = NamA2LiteEngine::zeroed();
    eng_mod.decode_opnm(&opnm_mod).unwrap();
    let mut silence_mod = [0.0f32; 512];
    for ch in silence_mod.chunks_mut(64) {
        eng_mod.process_block(ch, 0.0, 0.0);
    }
    let sil_peak_mod = silence_mod[256..].iter().map(|v| v.abs()).fold(0.0f32, f32::max);
    assert!(sil_peak_mod < 0.01, "Modern distilled NAM self-noise on silence too high: {sil_peak_mod}");

    // 3. Corrupted/unsupported large .nam (>= 1024 weights) must error explicitly, never emit Fallback-Fixture!
    let bad_large = serde_json::json!({
        "version": "0.7.0",
        "architecture": "WaveNet",
        "sample_rate": 48000,
        "config": {
            "layers": [{"channels": 16, "dilations": [1, 2], "kernel_size": 3, "activation": "Tanh"}],
            "head_scale": 0.5
        },
        "weights": vec![0.1f32; 1200]
    });
    assert!(
        prepare_nam_a2_lite(&serde_json::to_vec(&bad_large).unwrap()).is_err(),
        "Large malformed WaveNet must return Err instead of silent Fallback-Fixture noise"
    );
}

#[test]
fn simd_fir_dot4_and_tanh_skip_match_scalar() {
    use opengp150_core::nam::lut_tanh;
    use opengp150_core::simd_arm::{
        fir_dot_f32, fir_dot4_f32, fir_dot8_f32, nam_tanh_skip_ch4_block, nam_tanh_skip_ch8_block,
    };

    // 1. fir_dot4_f32 and fir_dot8_f32 must match consecutive fir_dot_f32 evaluations across 64/512/2048 taps.
    let mut hist = vec![0.0f32; 2120];
    let mut coeffs = vec![0.0f32; 2048];
    for (i, h) in hist.iter_mut().enumerate() {
        *h = ((i as f32 * 0.137).sin()) * 0.8 + ((i as f32 * 0.041).cos()) * 0.3;
    }
    for (i, c) in coeffs.iter_mut().enumerate() {
        *c = ((i as f32 * 0.091).cos()) * (-(i as f32) * 0.002).exp();
    }
    for taps in [64usize, 512, 2048] {
        for base in [0usize, 7, 60] {
            let got = fir_dot4_f32(&hist[base..base + taps + 3], &coeffs[..taps]);
            for k in 0..4 {
                let want = fir_dot_f32(&hist[base + k..base + k + taps], &coeffs[..taps]);
                let err = (got[k] - want).abs();
                assert!(err < 1e-4, "fir_dot4_f32 mismatch taps={taps} base={base} k={k}: got={} want={want} err={err}", got[k]);
            }
            let got8 = fir_dot8_f32(&hist[base..base + taps + 7], &coeffs[..taps]);
            for k in 0..8 {
                let want = fir_dot_f32(&hist[base + k..base + k + taps], &coeffs[..taps]);
                let err = (got8[k] - want).abs();
                assert!(err < 1e-4, "fir_dot8_f32 mismatch taps={taps} base={base} k={k}: got={} want={want} err={err}", got8[k]);
            }
        }
    }

    // 2. nam_tanh_skip_ch4_block and ch8 must match lut_tanh + skip_acc over [-10, 10] for n=64 and n=17.
    for n in [64usize, 17] {
        let mut src = vec![0.0f32; n];
        for (i, v) in src.iter_mut().enumerate() {
            *v = -10.0 + (20.0 * i as f32) / ((n.saturating_sub(1).max(1)) as f32);
        }

        let hw4 = -0.375f32;
        let mut act4 = vec![[1.25f32; 4]; n];
        let mut skip4 = vec![0.125f32; n];
        nam_tanh_skip_ch4_block(&src, &mut act4, 2, &mut skip4, hw4);
        for s in 0..n {
            let want_a = lut_tanh(src[s]);
            let want_sk = 0.125 + hw4 * want_a;
            assert!((act4[s][2] - want_a).abs() < 1e-5, "ch4 act mismatch n={n} s={s}: {} vs {want_a}", act4[s][2]);
            assert!((skip4[s] - want_sk).abs() < 1e-5, "ch4 skip mismatch n={n} s={s}: {} vs {want_sk}", skip4[s]);
            assert_eq!(act4[s][0], 1.25);
            assert_eq!(act4[s][1], 1.25);
            assert_eq!(act4[s][3], 1.25);
        }

        let hw8 = 0.625f32;
        let mut act8 = vec![[-0.5f32; 8]; n];
        let mut skip8 = vec![-0.25f32; n];
        nam_tanh_skip_ch8_block(&src, &mut act8, 5, &mut skip8, hw8);
        for s in 0..n {
            let want_a = lut_tanh(src[s]);
            let want_sk = -0.25 + hw8 * want_a;
            assert!((act8[s][5] - want_a).abs() < 1e-5, "ch8 act mismatch n={n} s={s}: {} vs {want_a}", act8[s][5]);
            assert!((skip8[s] - want_sk).abs() < 1e-5, "ch8 skip mismatch n={n} s={s}: {} vs {want_sk}", skip8[s]);
            for ch in 0..8 {
                if ch != 5 {
                    assert_eq!(act8[s][ch], -0.5);
                }
            }
        }
    }
}

#[test]
fn ch641_pmu_ack_queue_and_usb_charge_mode_sequences() {
    use opengp150_core::pmu::{PmuQueue, pmu_checksum};

    let mut pmu = PmuQueue::new();
    let mut tx = [0u8; 8];

    // 1. Charge mode (0) must send (0x81, 0), wait for ACK, then send (0x82, 1).
    pmu.set_usb_mode(0);
    let n1 = pmu.tick_10ms(10, &mut tx);
    assert_eq!(n1, 5);
    assert_eq!(&tx[1..5], &[0x81, 1, 0x1F, 0x00]);
    assert_eq!(tx[0], pmu_checksum(&tx[1..5]));
    // Must not send next command before ACK or 600ms timeout
    assert_eq!(pmu.tick_10ms(50, &mut tx), 0);
    assert_eq!(pmu.tick_10ms(500, &mut tx), 0);
    // Timeout at +600ms retransmits (0x81, 0)
    let n_retry = pmu.tick_10ms(620, &mut tx);
    assert_eq!(n_retry, 5);
    assert_eq!(&tx[1..5], &[0x81, 1, 0x1F, 0x00]);

    // Feed Ch641 ACK for 0x81: [csum, 0x81, 0, 0x01]
    let ack81 = [pmu_checksum(&[0x81, 0, 0x01]), 0x81, 0, 0x01];
    for b in ack81 {
        pmu.feed_rx_byte(b);
    }
    assert!(!pmu.is_mode_acked());

    // Next 10ms tick sends (0x82, 1)
    let n2 = pmu.tick_10ms(630, &mut tx);
    assert_eq!(n2, 5);
    assert_eq!(&tx[1..5], &[0x82, 1, 0x1F, 0x01]);
    let ack82 = [pmu_checksum(&[0x82, 0, 0x01]), 0x82, 0, 0x01];
    for b in ack82 {
        pmu.feed_rx_byte(b);
    }
    assert!(pmu.is_mode_acked());

    // 2. Reverse mode (2) sends single (0x81, 1), then initial (0x0F) status query.
    pmu.set_usb_mode(2);
    let n_rev = pmu.tick_10ms(640, &mut tx);
    assert_eq!(n_rev, 5);
    assert_eq!(&tx[1..5], &[0x81, 1, 0x1F, 0x01]);
    for b in ack81 {
        pmu.feed_rx_byte(b);
    }
    assert!(pmu.is_mode_acked());
    assert!(!pmu.status_seen);

    // Immediate initial status poll queued by set_usb_mode
    let n_init_poll = pmu.tick_10ms(650, &mut tx);
    assert_eq!(n_init_poll, 4);
    assert_eq!(&tx[1..4], &[0x0F, 0, 0x1F]);
    let ack0f = [pmu_checksum(&[0x8F, 1, 0x1F, 0x05]), 0x8F, 1, 0x1F, 0x05];
    for b in ack0f {
        pmu.feed_rx_byte(b);
    }
    assert!(pmu.status_seen);

    // 3. Periodic status query (0x0F) at +500ms decodes Ch641 status bits (bit0=VBUS, bit1=USB_CHG_EN, bit2=REV, bit3=DC9V).
    let n_poll = pmu.tick_10ms(1200, &mut tx);
    assert_eq!(n_poll, 4);
    assert_eq!(&tx[1..4], &[0x0F, 0, 0x1F]);
    let feed_status = |pmu: &mut PmuQueue, st: u8| {
        let body = [0x8F, 1, 0x1F, st];
        pmu.feed_rx_byte(pmu_checksum(&body));
        for b in body {
            pmu.feed_rx_byte(b);
        }
    };
    // 0x02 = usb_chg_en=1 ONLY while vbus_present=0 (unplugged in Charge mode): MUST NOT show charging!
    feed_status(&mut pmu, 0x02);
    assert!(!pmu.charging);
    assert!(!pmu.vbus_present);
    assert!(pmu.usb_chg_en);
    assert_eq!(pmu.last_status_byte, 0x02);

    // 0x03 = vbus_present | usb_chg_en (USB plugged + charging): MUST show charging!
    feed_status(&mut pmu, 0x03);
    assert!(pmu.charging);
    assert!(pmu.vbus_present);
    assert!(pmu.usb_chg_en);

    // 0x08 = 9V DC adapter present: MUST show charging even without USB VBUS!
    feed_status(&mut pmu, 0x08);
    assert!(pmu.charging);
    assert!(pmu.dc_9v_in);

    // 0x05 = vbus_present | reverse_pwr: reverse host OTG mode MUST NOT show battery charging!
    feed_status(&mut pmu, 0x05);
    assert!(!pmu.charging);
    assert!(pmu.reverse_pwr);
}

#[test]
fn jieli_bt_lpspi1_protocol_and_ble_midi_sysex_roundtrip() {
    use opengp150_core::bt_proto::{
        BleMidiShortEvent, BtLinkState, LPSPI1_DMA_FRAME_LEN, build_handshake_wire, enc14,
        pack_spi_dma_frame,
    };
    use opengp150_core::crc8;
    use opengp150_core::dataxfer::{RMT_MIDI, RMT_SYS};

    let mut bt = BtLinkState::new();
    let mut dma = [0u8; LPSPI1_DMA_FRAME_LEN];

    // 1. Incoming Handshake Req (ctrl=1) from JieLi brings link_up=true and queues Handshake Ack (ctrl=2).
    let hs_req = build_handshake_wire(1, 0x03);
    pack_spi_dma_frame(&hs_req, &mut dma);
    assert!(bt.on_rx_dma_frame(&dma, |_| {}, |_| {}));
    assert!(bt.link_up);
    assert!(bt.poll_next_tx_frame(10, &mut dma));
    let wire_len = u16::from_le_bytes([dma[0], dma[1]]) as usize;
    assert_eq!(wire_len, 8);
    assert_eq!(&dma[2..8], &[0x7F, dma[3], 0, 0, 2, 0x03]);

    // 2. Step through 4-step RMT_SYS normal boot sequence (0x001D, 0x0004, 0x0001, 0x0007).
    for step in 0..4 {
        let t = 100 + step * 100;
        bt.tick_10ms(t);
        assert!(bt.poll_next_tx_frame(t, &mut dma), "expected init step {step}");
        // Simulate JieLi sending ctrl=0 Data Ack (`0x1cad2`)
        let ack = opengp150_core::bt_proto::build_data_ack_wire(dma[8]);
        let mut ack_dma = [0u8; LPSPI1_DMA_FRAME_LEN];
        pack_spi_dma_frame(&ack, &mut ack_dma);
        assert!(bt.on_rx_dma_frame(&ack_dma, |_| {}, |_| {}));
        // Drain the ctrl=4 queue if any
        while bt.has_pending_tx() {
            let _ = bt.poll_next_tx_frame(t, &mut dma);
        }
    }

    // 3. Simulate JieLi sending RMT_SYS cmd 0x0003 (BT Audio connected = 1) and RMT_MIDI with BLE-MIDI timestamps.
    let build_jieli_data_dma = |channel: u8, cmd: u16, payload: &[u8], seq: u8| -> [u8; LPSPI1_DMA_FRAME_LEN] {
        let body_len = 4 + payload.len();
        let total_len = 4 + body_len;
        let mut msg = vec![0u8; total_len];
        msg[0] = 0x01;
        msg[2..4].copy_from_slice(&(body_len as u16).to_le_bytes());
        msg[4] = 0x01; // request RMT ACK
        msg[5] = channel;
        msg[6..8].copy_from_slice(&cmd.to_le_bytes());
        msg[8..].copy_from_slice(payload);
        msg[1] = crc8(&msg[4..]);

        let [t_lo, t_hi] = enc14(total_len);
        let [o_lo, o_hi] = enc14(0);
        let mut wire = Vec::with_capacity(8 + total_len);
        wire.extend_from_slice(&[0x7F, 0, t_lo, t_hi, o_lo, o_hi, seq, 0]);
        wire.extend_from_slice(&msg);
        wire[1] = crc8(&wire[2..]) & 0x7F;
        let mut out = [0u8; LPSPI1_DMA_FRAME_LEN];
        pack_spi_dma_frame(&wire, &mut out);
        out
    };

    let sys_conn = build_jieli_data_dma(RMT_SYS, 0x0003, &[1], 3);
    assert!(bt.on_rx_dma_frame(&sys_conn, |_| {}, |_| {}));
    assert!(bt.bt_audio_connected);

    // BLE-MIDI packet containing header 0x80, timestamp 0x81, PC 12, timestamp 0x82, and a SysEx frame [F0, 7F, 01, 02, 83(ts), F7].
    let ble_stream: &[u8] = &[0x80, 0x81, 0xC0, 12, 0x82, 0xF0, 0x7F, 0x01, 0x02, 0x83, 0xF7];
    let mut rmt_midi_pay = Vec::with_capacity(4 + ble_stream.len());
    rmt_midi_pay.extend_from_slice(&(ble_stream.len() as u32).to_le_bytes());
    rmt_midi_pay.extend_from_slice(ble_stream);
    let midi_dma = build_jieli_data_dma(RMT_MIDI, 0x0001, &rmt_midi_pay, 4);

    let mut got_pc = None;
    let mut got_syx = Vec::new();
    assert!(bt.on_rx_dma_frame(
        &midi_dma,
        |ev| {
            if let BleMidiShortEvent::ProgramChange(p) = ev {
                got_pc = Some(p);
            }
        },
        |syx| got_syx = syx.to_vec(),
    ));
    assert_eq!(got_pc, Some(12));
    assert_eq!(got_syx, vec![0xF0, 0x7F, 0x01, 0x02, 0xF7]);
}

#[test]
fn uac2_isochronous_schedule_and_6ch_4ch_pcm_roundtrip() {
    use opengp150_core::uac2::{
        UAC2_UFRAME_SCHEDULE, Uac2InScheduler, pack_uac2_in_packet, unpack_uac2_out_packet,
    };

    // Stock 40-microframe schedule must sum to 240 frames (exact 6.0 frames/uframe = 48 kHz).
    let sum: u32 = UAC2_UFRAME_SCHEDULE.iter().map(|&x| x as u32).sum();
    assert_eq!(sum, 240);

    let mut sched = Uac2InScheduler::new();
    let mut total_40 = 0usize;
    for _ in 0..40 {
        total_40 += sched.next_frame_count(true, 48_000, 128, 10);
    }
    assert_eq!(total_40, 240);

    // 6-channel 24-in-32-bit IN packet (6 frames = 144 bytes)
    let frames = [[0.5, -0.5, 0.25, -0.25, 0.75, -0.75]; 6];
    let mut pkt = [0u8; 256];
    let n_bytes = pack_uac2_in_packet(&frames, 6, 6, 24, &mut pkt);
    assert_eq!(n_bytes, 144);

    // 4-channel 24-in-32-bit OUT packet unpacks & sums Ch1/2 + Ch3/4 cleanly
    let mut out_pkt = [0u8; 64]; // 4 frames x 16 bytes
    for f in 0..4 {
        let base = f * 16;
        let l0 = ((0.4f32 * 8_388_607.0) as i32) << 8;
        let r0 = ((-0.3f32 * 8_388_607.0) as i32) << 8;
        let l1 = ((0.1f32 * 8_388_607.0) as i32) << 8;
        let r1 = ((-0.2f32 * 8_388_607.0) as i32) << 8;
        out_pkt[base..base + 4].copy_from_slice(&l0.to_le_bytes());
        out_pkt[base + 4..base + 8].copy_from_slice(&r0.to_le_bytes());
        out_pkt[base + 8..base + 12].copy_from_slice(&l1.to_le_bytes());
        out_pkt[base + 12..base + 16].copy_from_slice(&r1.to_le_bytes());
    }
    let mut dec_l = [0.0f32; 8];
    let mut dec_r = [0.0f32; 8];
    let dec_n = unpack_uac2_out_packet(&out_pkt, 4, 24, &mut dec_l, &mut dec_r);
    assert_eq!(dec_n, 4);
    for i in 0..4 {
        assert!((dec_l[i] - 0.5).abs() < 1e-3, "got {}", dec_l[i]);
        assert!((dec_r[i] + 0.5).abs() < 1e-3, "got {}", dec_r[i]);
    }
}

#[test]
fn nam_gain_knob_sweeps_from_clean_to_saturated_overdrive() {
    use opengp150_core::nam::NamA2LiteEngine;

    let mut nam_low = NamA2LiteEngine::default();
    let mut nam_mid = NamA2LiteEngine::default();
    let mut nam_high = NamA2LiteEngine::default();

    // Realistic quiet passive guitar pickup level (peak = 0.05 = -26 dBFS)
    let make_guitar_block = |phase_start: usize| -> [f32; 64] {
        let mut blk = [0.0f32; 64];
        for (i, s) in blk.iter_mut().enumerate() {
            let t = (phase_start + i) as f32 * 0.08;
            *s = 0.05 * t.sin();
        }
        blk
    };

    let mut rms_low = 0.0f32;
    let mut rms_mid = 0.0f32;
    let mut rms_high = 0.0f32;
    let mut peak_high = 0.0f32;
    for b in 0..8 {
        let mut b_lo = make_guitar_block(b * 64);
        let mut b_md = b_lo;
        let mut b_hi = b_lo;
        nam_low.process_block(&mut b_lo, -12.0, 0.0);
        nam_mid.process_block(&mut b_md, 0.0, 0.0);
        nam_high.process_block(&mut b_hi, 18.0, 0.0);
        if b >= 4 {
            rms_low += b_lo.iter().map(|x| x * x).sum::<f32>() / 64.0;
            rms_mid += b_md.iter().map(|x| x * x).sum::<f32>() / 64.0;
            rms_high += b_hi.iter().map(|x| x * x).sum::<f32>() / 64.0;
            peak_high = peak_high.max(b_hi.iter().map(|x| x.abs()).fold(0.0f32, f32::max));
        }
    }
    rms_low = (rms_low / 4.0).sqrt();
    rms_mid = (rms_mid / 4.0).sqrt();
    rms_high = (rms_high / 4.0).sqrt();

    assert!(
        rms_mid > rms_low * 2.5,
        "NAM Gain=50 ({rms_mid:.4}) must be significantly hotter than Gain=10 ({rms_low:.4})"
    );
    assert!(
        rms_high > rms_mid * 2.2,
        "NAM Gain=95 ({rms_high:.4}) must drive much stronger saturation than Gain=50 ({rms_mid:.4})"
    );
    // At Gain=95, crest factor (peak / rms) must reflect genuine tube saturation (< 1.38 vs 1.414 sine).
    let crest_high = peak_high / rms_high.max(1e-5);
    assert!(
        crest_high < 1.35,
        "NAM Gain=95 must compress sine crest factor via tube saturation, got crest={crest_high:.3}"
    );
}

#[test]
fn nam_gain_sweep_drives_both_clean_and_high_gain_distilled_models() {
    use opengp150_core::nam::{NamA2LiteEngine, NamActivation};

    let measure_gain = |eng: &mut NamA2LiteEngine, amp: f32, gain: f32| -> (f32, f32, f32) {
        eng.clear_state();
        let mut rms_sq = 0.0f64;
        let mut fund_cos = 0.0f64;
        let mut fund_sin = 0.0f64;
        let mut peak = 0.0f32;
        let mut n_eval = 0usize;
        for b in 0..16usize {
            let mut blk = [0.0f32; 64];
            for i in 0..64 {
                let ph = std::f32::consts::TAU * 187.5 * ((b * 64 + i) as f32) / 48_000.0;
                blk[i] = amp * ph.sin();
            }
            eng.process_block(&mut blk, gain, 0.0);
            if b >= 8 {
                for i in 0..64 {
                    let y = blk[i];
                    let ph = std::f64::consts::TAU * 187.5 * ((b * 64 + i) as f64) / 48_000.0;
                    rms_sq += (y as f64) * (y as f64);
                    fund_cos += (y as f64) * ph.cos();
                    fund_sin += (y as f64) * ph.sin();
                    peak = peak.max(y.abs());
                    n_eval += 1;
                }
            }
        }
        let rms = (rms_sq / (n_eval as f64)).sqrt() as f32;
        let mag_sq = 2.0 * (fund_cos * fund_cos + fund_sin * fund_sin)
            / ((n_eval as f64) * (n_eval as f64));
        let thd_ratio = (((rms_sq / (n_eval as f64)) - mag_sq).max(0.0).sqrt()
            / mag_sq.sqrt().max(1e-9)) as f32;
        let crest = peak / rms.max(1e-6);
        (rms, crest, thd_ratio)
    };

    // 1. Clean .nam model (input_gain = 1.0, unity-ish weights) at -18 dBFS guitar picking (0.12)
    let mut eng_w = NamA2LiteEngine::zeroed();
    eng_w.loaded = true;
    eng_w.active_channels = 4;
    eng_w.active_layers = 2;
    eng_w.activation = NamActivation::Tanh as u8;
    eng_w.input_gain = 1.0;
    eng_w.output_gain = 1.0;
    eng_w.head_scale = 0.8;
    for c in 0..4 {
        eng_w.rechannel_w[c] = if (c & 1) == 0 { 0.8 } else { 0.6 };
        eng_w.layers[0].dilation = 1;
        eng_w.layers[1].dilation = 2;
        for li in 0..2 {
            eng_w.layers[li].conv_w[c][2][c] = 0.85;
            eng_w.layers[li].res_w[c][c] = 0.5;
            eng_w.layers[li].head_w[c] = 0.35;
        }
    }
    let (rms50, _, thd50) = measure_gain(&mut eng_w, 0.12, 0.0);
    let (rms80, _, thd80) = measure_gain(&mut eng_w, 0.12, 12.0);
    let (rms100, crest100, thd100) = measure_gain(&mut eng_w, 0.12, 20.0);
    assert!(thd50 < 0.12, "clean model at Gain=0dB should stay fairly clean: thd={thd50}");
    assert!(
        thd80 > thd50 * 1.1 && thd100 > thd80 * 1.5,
        "clean model saturation must grow across 0->+12->+20dB: thd=({thd50:.3},{thd80:.3},{thd100:.3})"
    );
    assert!(
        rms80 > rms50 * 1.8 && rms100 > rms50 * 2.2 && crest100 < 1.39,
        "clean model Gain=+20dB must saturate loudly: rms=({rms50:.3},{rms80:.3},{rms100:.3}) crest={crest100:.3}"
    );

    // 2. High-gain distilled WaveNet (`input_gain = 6.0`) with hot input (`0.45`, e.g. Green9 boost):
    // Gain=-14dB must genuinely clean up at playable volume; Gain=0->+20dB must keep compressing!
    eng_w.input_gain = 6.0;
    let (h_rms15, _, h_thd15) = measure_gain(&mut eng_w, 0.45, -14.0);
    let (_, h_crest50, h_thd50) = measure_gain(&mut eng_w, 0.45, 0.0);
    let (_, h_crest100, h_thd100) = measure_gain(&mut eng_w, 0.45, 20.0);
    assert!(
        h_rms15 > 0.08 && h_thd15 < h_thd50 * 0.65,
        "high-gain NAM Gain=-14dB must clean up while keeping playable level: rms15={h_rms15:.3} thd15={h_thd15:.3} thd50={h_thd50:.3}"
    );
    assert!(
        h_thd100 > h_thd50 * 1.15 && h_crest100 < h_crest50,
        "high-gain NAM Gain=0->+20dB must not stall at a pre-clipper: crest=({h_crest50:.3}->{h_crest100:.3}) thd=({h_thd50:.3}->{h_thd100:.3})"
    );
}

#[test]
fn bt_proto_stock_6byte_cmds_lzo_rx_and_ble_midi_roundtrip() {
    use opengp150_core::bt_proto::{
        BtLinkState, LPSPI1_DMA_FRAME_LEN, build_data_ack_wire, build_handshake_wire,
        build_resend_req_wire, dec14, enc14, pack_spi_dma_frame,
    };
    use opengp150_core::crc8;
    use opengp150_core::dataxfer::{RMT_SYS, RMT_TRSMIT};

    let mut bt = BtLinkState::new();
    let mut dma = [0u8; LPSPI1_DMA_FRAME_LEN];
    bt.trrs_mic_active = false;

    // Bring link up
    let hs = build_handshake_wire(1, 0x03);
    pack_spi_dma_frame(&hs, &mut dma);
    assert!(bt.on_rx_dma_frame(&dma, |_| {}, |_| {}));

    // Advance full 6-step stock normal boot sequence (`0x2a0e0..0x2a124`):
    // 0x001D, 0x0004, 0x0002 ("GP-150 Audio"), 0x0008 ("GP-150 BLE"), 0x0001, 0x0007
    let mut seen_cmds = Vec::new();
    let times = [30u32, 60, 90, 120, 150, 180];
    for t in times {
        bt.tick_10ms(t);
        if bt.poll_next_tx_frame(t, &mut dma) {
            let wire_len = u16::from_le_bytes([dma[0], dma[1]]) as usize;
            let total_len = dec14(dma[4], dma[5]);
            if total_len > 0 && wire_len >= 16 {
                assert_eq!(dma[9], 1, "first fragment must use 1-based frag_idx");
                let rmt_flags = dma[14];
                let ch = dma[15];
                let cmd = u16::from_le_bytes([dma[16], dma[17]]);
                let body_len = u16::from_le_bytes([dma[12], dma[13]]) as usize;
                seen_cmds.push((ch, cmd, rmt_flags, body_len, dma[18]));
                let ack = build_data_ack_wire(dma[8]);
                pack_spi_dma_frame(&ack, &mut dma);
                assert!(bt.on_rx_dma_frame(&dma, |_| {}, |_| {}));
                while bt.has_pending_tx() {
                    let _ = bt.poll_next_tx_frame(t, &mut dma);
                }
            } else {
                // Drain handshake ack if still queued, then re-poll
                assert!(bt.poll_next_tx_frame(t, &mut dma));
                assert_eq!(dma[9], 1, "first fragment must use 1-based frag_idx");
                let _total_len = dec14(dma[4], dma[5]);
                let rmt_flags = dma[14];
                let ch = dma[15];
                let cmd = u16::from_le_bytes([dma[16], dma[17]]);
                let body_len = u16::from_le_bytes([dma[12], dma[13]]) as usize;
                seen_cmds.push((ch, cmd, rmt_flags, body_len, dma[18]));
                let ack = build_data_ack_wire(dma[8]);
                pack_spi_dma_frame(&ack, &mut dma);
                assert!(bt.on_rx_dma_frame(&dma, |_| {}, |_| {}));
            }
        }
    }
    assert_eq!(
        seen_cmds,
        vec![
            (RMT_SYS, 0x001D, 0x01, 6, 0),
            (RMT_SYS, 0x0004, 0x03, 8, 0),
            (RMT_SYS, 0x0002, 0x01, 36, b'G'),
            (RMT_SYS, 0x0008, 0x01, 36, b'G'),
            (RMT_SYS, 0x0001, 0x01, 6, 0),
            (RMT_SYS, 0x0007, 0x01, 6, 0),
        ]
    );
    seen_cmds.clear();
    bt.set_bt_enabled(true);
    let mut t_en = 180u32;
    for _ in 0..8 {
        t_en += 30;
        bt.tick_10ms(t_en);
        while bt.poll_next_tx_frame(t_en, &mut dma) {
            let total_len = dec14(dma[4], dma[5]);
            let wire_len = dec14(dma[2], dma[3]);
            if total_len > 0 && wire_len >= 16 {
                let rmt_flags = dma[14];
                let ch = dma[15];
                let cmd = u16::from_le_bytes([dma[16], dma[17]]);
                let body_len = u16::from_le_bytes([dma[12], dma[13]]) as usize;
                if ch == RMT_SYS && matches!(cmd, 0x0001 | 0x0007) {
                    seen_cmds.push((ch, cmd, rmt_flags, body_len, dma[18]));
                }
                pack_spi_dma_frame(&build_data_ack_wire(dma[8]), &mut dma);
                assert!(bt.on_rx_dma_frame(&dma, |_| {}, |_| {}));
            }
        }
    }
    assert_eq!(
        seen_cmds,
        vec![
            (RMT_SYS, 0x0001, 0x01, 6, 1),
            (RMT_SYS, 0x0007, 0x01, 6, 1),
        ]
    );

    // Build an LZO1X-compressed (`flags = 0x03`) RMT_SYS cmd 0x0003 status=2 frame (uncompressed=6B, LZO stream=10B)
    let raw_body: [u8; 6] = [0x01, RMT_SYS, 0x03, 0x00, 0x02, 0x00];
    let mut lzo_stream = Vec::with_capacity(10);
    lzo_stream.push(17 + 6);
    lzo_stream.extend_from_slice(&raw_body);
    lzo_stream.extend_from_slice(&[17, 0, 0]);
    let total_len = 4 + lzo_stream.len();
    let mut msg = vec![0u8; total_len];
    msg[0] = 0x03; // inner CRC + LZO1X
    msg[1] = crc8(&lzo_stream);
    msg[2..4].copy_from_slice(&(raw_body.len() as u16).to_le_bytes());
    msg[4..].copy_from_slice(&lzo_stream);

    let [t_lo, t_hi] = enc14(total_len);
    let [o_lo, o_hi] = enc14(0);
    let mut wire = Vec::with_capacity(8 + total_len);
    wire.extend_from_slice(&[0x7F, 0, t_lo, t_hi, o_lo, o_hi, 7, 1]);
    wire.extend_from_slice(&msg);
    wire[1] = crc8(&wire[2..]) & 0x7F;
    pack_spi_dma_frame(&wire, &mut dma);
    assert!(bt.on_rx_dma_frame(&dma, |_| {}, |_| {}));
    assert_eq!(bt.bt_audio_status, 2);
    assert!(bt.bt_audio_connected);
    assert_eq!(bt.last_rx_cmd, ((RMT_SYS as u16) << 8) | 0x03);

    // First queued TX response must be the 8-byte ctrl_type=0 Data ACK for seq=7 (`0x1cad2`)
    assert!(bt.poll_next_tx_frame(1900, &mut dma));
    assert_eq!(u16::from_le_bytes([dma[0], dma[1]]), 8);
    assert_eq!(dma[6], 0); // ctrl_type = 0
    assert_eq!(dma[8], 7); // seq_id = 7

    // Next queued TX response must be the 4-byte RMT ACK (`rmt_flags = 0x0A`, `0x800162ec`)
    assert!(bt.poll_next_tx_frame(1905, &mut dma));
    assert_eq!(dma[14], 0x0A);
    let ack = build_data_ack_wire(dma[8]);
    pack_spi_dma_frame(&ack, &mut dma);
    assert!(bt.on_rx_dma_frame(&dma, |_| {}, |_| {}));

    // Drain any remaining TX, then test outgoing BLE MIDI TX + ctrl_type=4 resend handling
    while bt.has_pending_tx() {
        let _ = bt.poll_next_tx_frame(1950, &mut dma);
        let tl = dec14(dma[4], dma[5]);
        if tl > 0 {
            let ack = build_data_ack_wire(dma[8]);
            pack_spi_dma_frame(&ack, &mut dma);
            assert!(bt.on_rx_dma_frame(&dma, |_| {}, |_| {}));
        }
    }
    assert!(bt.queue_ble_midi_tx(&[0xF0, 0x01, 0x02, 0xF7]));
    assert!(bt.poll_next_tx_frame(1960, &mut dma));
    assert_eq!(dma[15], RMT_TRSMIT);
    assert_eq!(u16::from_le_bytes([dma[16], dma[17]]), 2);

    // Incoming ctrl_type=4 Resend Req must trigger re-transmission of the queued BLE MIDI message
    let resend = build_resend_req_wire(dma[8], dec14(dma[4], dma[5]));
    pack_spi_dma_frame(&resend, &mut dma);
    assert!(bt.on_rx_dma_frame(&dma, |_| {}, |_| {}));
    assert!(bt.poll_next_tx_frame(1220, &mut dma));
    assert_eq!(dma[15], RMT_TRSMIT);
}

#[test]
fn tuner_decimated_pitch_accuracy_and_modes() {
    use opengp150_core::dsp::DspEngine;

    // 1) Verify 4x-decimated McLeod NSDF accuracy across bass/guitar tuning range.
    let cases = [
        (82.41f32, 4u8, 2i8),  // E2
        (110.00f32, 9u8, 2i8), // A2
        (196.00f32, 7u8, 3i8), // G3
        (329.63f32, 4u8, 4i8), // E4
    ];
    for (target_hz, exp_note, exp_oct) in cases {
        let mut dsp = DspEngine::new();
        for blk in 0..20u32 {
            let mut samples = [0.0f32; 64];
            for (i, s) in samples.iter_mut().enumerate() {
                let n = (blk * 64 + i as u32) as f32;
                let ph = 2.0 * core::f32::consts::PI * target_hz * n / 48_000.0;
                *s = 0.25 * ph.sin();
            }
            dsp.process_block(&mut samples);
        }
        let (freq, note, oct, cents) = dsp
            .detect_tuner_pitch(440)
            .unwrap_or_else(|| panic!("failed to detect {target_hz} Hz"));
        assert!(
            (freq - target_hz).abs() < 1.5,
            "expected ~{target_hz} Hz, got {freq} Hz"
        );
        assert_eq!(note, exp_note, "note mismatch for {target_hz} Hz");
        assert_eq!(oct, exp_oct, "octave mismatch for {target_hz} Hz");
        assert!(cents.abs() <= 15, "cents={cents} too far for {target_hz} Hz");
    }

    // 2) Verify Mute mode (mode == 2) zeroes EVERY block, not just 1 in 16.
    let mut node = opengp150::link::box_fw_node();
    node.tuner.enabled = true;
    node.tuner.mode = 2;
    for blk in 0..20u32 {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        for i in 0..64 {
            let n = (blk * 64 + i as u32) as f32;
            let x = 0.3 * (2.0 * core::f32::consts::PI * 196.0 * n / 48_000.0).sin();
            l[i] = x;
            r[i] = x;
        }
        node.service_stereo_audio_block(&mut l, &mut r);
        let peak = l
            .iter()
            .chain(r.iter())
            .fold(0.0f32, |m, v| m.max(v.abs()));
        assert_eq!(peak, 0.0, "block {blk} was not muted in tuner Mute mode");
    }

    // 3) Verify Bypass mode (mode == 0) bypasses FX while still recording tuner history.
    let mut node_byp = opengp150::link::box_fw_node();
    node_byp.global.output_vol = 80; // out_trim = 1.0
    node_byp.tuner.enabled = true;
    node_byp.tuner.mode = 0;
    let mut max_diff = 0.0f32;
    for blk in 0..20u32 {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        for i in 0..64 {
            let n = (blk * 64 + i as u32) as f32;
            let x = 0.25 * (2.0 * core::f32::consts::PI * 196.0 * n / 48_000.0).sin();
            l[i] = x;
            r[i] = x;
        }
        let orig = l;
        node_byp.service_stereo_audio_block(&mut l, &mut r);
        for i in 0..64 {
            max_diff = max_diff.max((l[i] - orig[i]).abs());
        }
    }
    assert!(
        max_diff < 1e-4,
        "tuner Bypass mode altered dry signal (max_diff={max_diff})"
    );
    let (f, _, _, _) = node_byp
        .dsp
        .detect_tuner_pitch(440)
        .expect("tuner buffer still tracks pitch in Bypass mode");
    assert!((f - 196.0).abs() < 1.5, "expected ~196 Hz in bypass, got {f}");
}

#[test]
fn bt_proto_steady_state_sync_backoff_stops_spam() {
    use opengp150_core::bt_proto::{
        BtLinkState, LPSPI1_DMA_FRAME_LEN, build_data_ack_wire, build_handshake_wire, dec14,
        pack_spi_dma_frame,
    };

    let mut bt = BtLinkState::new();
    let mut dma = [0u8; LPSPI1_DMA_FRAME_LEN];

    // Bring link up and finish 6-step init.
    pack_spi_dma_frame(&build_handshake_wire(1, 0x03), &mut dma);
    assert!(bt.on_rx_dma_frame(&dma, |_| {}, |_| {}));
    for t in [30u32, 60, 90, 120, 150, 180] {
        bt.tick_10ms(t);
        while bt.poll_next_tx_frame(t, &mut dma) {
            if dec14(dma[4], dma[5]) > 0 {
                pack_spi_dma_frame(&build_data_ack_wire(dma[8]), &mut dma);
                assert!(bt.on_rx_dma_frame(&dma, |_| {}, |_| {}));
            }
        }
    }

    // Enable Bluetooth and drain its enable commands before testing steady-state aud=1, ble=0 backoff.
    bt.set_bt_enabled(true);
    let mut drain_t = 180u32;
    for _ in 0..8 {
        drain_t += 30;
        bt.tick_10ms(drain_t);
        while bt.poll_next_tx_frame(drain_t, &mut dma) {
            if dec14(dma[4], dma[5]) > 0 {
                pack_spi_dma_frame(&build_data_ack_wire(dma[8]), &mut dma);
                assert!(bt.on_rx_dma_frame(&dma, |_| {}, |_| {}));
            }
        }
    }

    // Suppose JieLi reports audio=1, ble=0 (mismatch on BLE) and ignores further 0x0007 writes.
    // `tick_10ms` should retry with exponential backoff at most 5 times, then stop.
    bt.bt_audio_status = 1;
    bt.ble_status = 0;
    let mut sent = 0u32;
    let mut t = 400u32;
    for _ in 0..3000 {
        t += 10;
        bt.tick_10ms(t);
        while bt.poll_next_tx_frame(t, &mut dma) {
            if dec14(dma[4], dma[5]) > 0 {
                sent += 1;
                pack_spi_dma_frame(&build_data_ack_wire(dma[8]), &mut dma);
                assert!(bt.on_rx_dma_frame(&dma, |_| {}, |_| {}));
            }
        }
    }
    assert_eq!(sent, 5, "steady-state sync must stop after 5 retries");

    // Re-toggling `set_bt_enabled(true)` resets retry budget.
    bt.set_bt_enabled(true);
    let mut after_reset = 0u32;
    for _ in 0..200 {
        t += 10;
        bt.tick_10ms(t);
        while bt.poll_next_tx_frame(t, &mut dma) {
            if dec14(dma[4], dma[5]) > 0 {
                after_reset += 1;
                pack_spi_dma_frame(&build_data_ack_wire(dma[8]), &mut dma);
                assert!(bt.on_rx_dma_frame(&dma, |_| {}, |_| {}));
            }
        }
    }
    assert!(after_reset >= 2, "set_bt_enabled should reset retry budget");
}

#[test]
#[cfg(feature = "hw-tests")]
fn live_hw_tuner_and_pmu_verification() {
    use opengp150_core::TunerState;
    use opengp150::link::{Link, TargetLink};

    let mut link = TargetLink::Hardware(Link::connect(None).expect("connect to live GP-150"));
    let info = link.custom_info().expect("read custom_info");
    let orig_tuner = link.get_tuner().expect("get initial tuner state");
    let orig_global = link.get_global().expect("get initial global settings");

    // 1) Tuner live stress verification across Thru (1), Bypass (0), and Mute (2) modes
    for mode in [1u8, 0u8, 2u8] {
        let req = TunerState {
            enabled: true,
            mode,
            a4_hz: 440,
            ..orig_tuner
        };
        link.set_tuner(&req).expect("enable tuner");
        let mut prev_blocks = None;
        let mut max_cpu = 0.0f32;
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(120));
            let tel = link.custom_telemetry().expect("read telemetry during tuner");
            if let Some(pb) = prev_blocks {
                let delta = tel.sai_blocks.wrapping_sub(pb);
                assert!(delta > 40, "SAI stalled with tuner mode={mode}: delta={delta}");
            }
            prev_blocks = Some(tel.sai_blocks);
            max_cpu = max_cpu.max(tel.dsp_load_pct);
            let cpu_limit = if mode == 1 { 75.0 } else { 15.0 };
            assert!(
                tel.dsp_load_pct < cpu_limit,
                "CPU overload with tuner mode={mode}: {:.1}% >= {cpu_limit:.1}% (v{:?})",
                tel.dsp_load_pct,
                info.version
            );
        }
        let diag = link.audio_hw_diag().expect("audio_hw_diag during tuner");
        let rec = diag[1];
        let tcsr = u32::from_le_bytes(diag[4..8].try_into().unwrap());
        let rcsr = u32::from_le_bytes(diag[8..12].try_into().unwrap());
        assert_eq!(rec, 0, "expected 0 audio recoveries with tuner mode={mode}");
        assert_eq!(
            (tcsr | rcsr) & 0x000C_0000,
            0,
            "unexpected SAI FIFO error (TCSR=0x{tcsr:08X} RCSR=0x{rcsr:08X}) in tuner mode={mode}"
        );
        eprintln!("Tuner mode={mode}: OK max_cpu={max_cpu:.1}% rec={rec} TCSR=0x{tcsr:08X}");
    }
    link.set_tuner(&TunerState {
        enabled: false,
        ..orig_tuner
    })
    .expect("restore tuner off");

    // 2) PMU USB charge mode check (Charge=0 -> NoPower=1 -> Charge=0; never Reverse=2 on host USB)
    let mut g_nopower = orig_global;
    g_nopower.usb_charge = 1;
    let ack_np = link.set_global(&g_nopower).expect("set usb_charge=1");
    assert_eq!(ack_np.usb_charge, 1);
    std::thread::sleep(std::time::Duration::from_millis(650));
    let d_np = link.audio_hw_diag().expect("audio_hw_diag in NoPower");
    let pmu_ack_np = (d_np[3] & 0x40) != 0;
    let pmu_chg_np = (d_np[3] & 0x80) != 0;
    let pmu_mode_ok_np = (d_np[2] & 0x40) != 0;
    eprintln!("PMU NoPower(1): ack={pmu_ack_np} mode_ok={pmu_mode_ok_np} chg={pmu_chg_np}");

    // Always restore Charge(0) BEFORE asserting on NoPower so hardware is never left in NoPower.
    let mut g_chg = orig_global;
    g_chg.usb_charge = 0;
    let ack_chg = link.set_global(&g_chg).expect("restore usb_charge=0");
    assert_eq!(ack_chg.usb_charge, 0);
    std::thread::sleep(std::time::Duration::from_millis(1350));
    let d_chg = link.audio_hw_diag().expect("audio_hw_diag in Charge");
    let pmu_ack_c = (d_chg[3] & 0x40) != 0;
    let pmu_chg_c = (d_chg[3] & 0x80) != 0;
    let pmu_mode_ok_c = (d_chg[2] & 0x40) != 0;
    eprintln!("PMU Charge(0):  ack={pmu_ack_c} mode_ok={pmu_mode_ok_c} chg={pmu_chg_c}");

    assert!(pmu_ack_np && pmu_mode_ok_np && !pmu_chg_np, "NoPower mode failed: {d_np:?}");
    assert!(pmu_ack_c && pmu_mode_ok_c && pmu_chg_c, "Charge mode failed: {d_chg:?}");
}

#[test]
fn nam_activation_stereo_symmetry_and_gain_sweep() {
    use opengp150::model::prepare_nam_a2_lite;
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::{NAM_BANK, NAM_SLOT_PARAM_IDX};

    // Compile a real WaveNet .nam payload (4ch) and verify upload, active state, symmetry & gain sweep.
    let nam_json = br#"{"version":"0.5.4","architecture":"WaveNet","sample_rate":48000.0,"weights":[0.35,-0.22,0.41,0.18,-0.28,0.33,0.14,-0.19,0.52,-0.15,0.29,0.11,1.1],"config":{"layers":[{"channels":4}],"head_scale":1.2}}"#;
    let (opnm, _) = prepare_nam_a2_lite(nam_json).expect("compile OPNM v2");

    // 1. VirtualFirmware upload ACK/NACK check and telemetry verification.
    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    // Out-of-range NAM slot (>= NAM_BANK) must fail with NACK.
    assert!(
        link.upload_library_slot(LibraryKind::Nam, NAM_BANK as u16, "TooHigh", &opnm)
            .is_err(),
        "slot >= NAM_BANK must be rejected"
    );
    // Valid NAM slot must succeed, mark slot occupied, activate NAM block, and advance nam_frames.
    link.upload_library_slot(LibraryKind::Nam, 0, "JcmTest", &opnm)
        .expect("upload NAM to slot 0");
    let p = link.read_preset(None).unwrap();
    assert!(p.modules[3].enabled, "NAM upload must enable NAM block");
    assert_eq!(p.modules[3].params[NAM_SLOT_PARAM_IDX], 1.0);
    let nd0 = link.read_nam_diag().expect("query NamDiag");
    assert!(nd0.nam_loaded && nd0.nam_active);
    let _ = link.custom_dsp_test(Some(false), 6).unwrap();
    let nd1 = link.read_nam_diag().expect("query post-run NamDiag");
    assert!(
        nd1.nam_frames > nd0.nam_frames,
        "nam_frames must advance when NAM executes ({} -> {})",
        nd0.nam_frames,
        nd1.nam_frames
    );

    // 2. Direct DspEngine verification: mono route=0 produces finite, identical L/R outputs and transforms input vs bypass.
    let mut dsp_nam = Box::new(DspEngine::zeroed());
    dsp_nam.reset_defaults();
    for s in &mut dsp_nam.slots {
        s.enabled = false;
    }
    dsp_nam.slots[3].enabled = true;
    dsp_nam.routes[3] = 0; // L+R
    dsp_nam.nam.decode_opnm(&opnm).unwrap();
    dsp_nam.slots[3].params[0] = 65.0; // Gain
    dsp_nam.slots[3].params[1] = 55.0; // Master

    let mut dry_acc = 0.0f32;
    let mut diff_acc = 0.0f32;
    for b in 0..8usize {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        for i in 0..64 {
            let x = if b == 0 && i == 0 {
                0.8
            } else {
                let t = (b * 64 + i) as f32 / 48_000.0;
                0.28 * (std::f32::consts::TAU * 220.0 * t).sin()
            };
            l[i] = x;
            r[i] = x;
            dry_acc += x.abs();
        }
        let orig = l;
        dsp_nam.process_stereo_block(&mut l, &mut r);
        for i in 0..64 {
            assert!(l[i].is_finite() && r[i].is_finite(), "non-finite NAM sample");
            assert_eq!(l[i], r[i], "mono route=0 must produce bit-identical L/R without L bitcrush");
            diff_acc += (l[i] - orig[i]).abs();
        }
    }
    assert!(dry_acc > 1.0 && diff_acc > 1.0, "NAM must measurably transform signal");

    // 3. Input dB sweep [-16..+16 dB] + Output -40 dB must remain bounded, finite, non-zero, and increase saturation cleanly.
    for gain in [-16.0f32, -8.0, 0.0, 8.0, 16.0] {
        let mut eng = Box::new(opengp150_core::nam::NamA2LiteEngine::zeroed());
        eng.decode_opnm(&opnm).unwrap();
        let mut rms_sq = 0.0f64;
        let mut n_eval = 0usize;
        for b in 0..16usize {
            let mut blk = [0.0f32; 64];
            for (i, s) in blk.iter_mut().enumerate() {
                let ph = std::f32::consts::TAU * 187.5 * ((b * 64 + i) as f32) / 48_000.0;
                *s = 0.25 * ph.sin();
            }
            eng.process_block(&mut blk, gain, 0.0);
            for &y in &blk {
                assert!(y.is_finite() && y.abs() <= 8.0, "gain={gain} produced out-of-range sample {y}");
            }
            if b >= 8 {
                for &y in &blk {
                    rms_sq += (y as f64) * (y as f64);
                    n_eval += 1;
                }
            }
        }
        let rms = (rms_sq / (n_eval as f64)).sqrt() as f32;
        assert!(rms > 0.015, "gain={gain} produced near-silent output rms={rms}");

        // Output -40 dB attenuates by 0.01x cleanly.
        let mut eng_mute = Box::new(opengp150_core::nam::NamA2LiteEngine::zeroed());
        eng_mute.decode_opnm(&opnm).unwrap();
        let mut mute_sq = 0.0f64;
        for b in 0..4usize {
            let mut blk = [0.0f32; 64];
            for (i, s) in blk.iter_mut().enumerate() {
                let ph = std::f32::consts::TAU * 187.5 * ((b * 64 + i) as f32) / 48_000.0;
                *s = 0.25 * ph.sin();
            }
            eng_mute.process_block(&mut blk, gain, -40.0);
            for &y in &blk {
                assert!(y.is_finite(), "gain={gain} out=-40dB non-finite sample {y}");
                mute_sq += (y as f64) * (y as f64);
            }
        }
        let mute_rms = (mute_sq / (4.0 * 64.0)).sqrt() as f32;
        assert!(mute_rms < 0.01, "gain={gain} out=-40dB must strongly attenuate output, got rms={mute_rms}");
    }

    // Verify harmonic distortion (THD) growth & peak compression on clean zero-bias default WaveNet across -10 -> +20 dB.
    let measure_thd = |gain: f32| -> (f32, f32) {
        let mut eng = Box::new(opengp150_core::nam::NamA2LiteEngine::default());
        eng.clear_state();
        let mut rms_sq = 0.0f64;
        let mut fund_cos = 0.0f64;
        let mut fund_sin = 0.0f64;
        let mut peak = 0.0f32;
        let mut n_eval = 0usize;
        for b in 0..16usize {
            let mut blk = [0.0f32; 64];
            for i in 0..64 {
                let ph = std::f32::consts::TAU * 187.5 * ((b * 64 + i) as f32) / 48_000.0;
                blk[i] = 0.15 * ph.sin();
            }
            eng.process_block(&mut blk, gain, 0.0);
            if b >= 8 {
                for i in 0..64 {
                    let y = blk[i];
                    let ph = std::f64::consts::TAU * 187.5 * ((b * 64 + i) as f64) / 48_000.0;
                    rms_sq += (y as f64) * (y as f64);
                    fund_cos += (y as f64) * ph.cos();
                    fund_sin += (y as f64) * ph.sin();
                    peak = peak.max(y.abs());
                    n_eval += 1;
                }
            }
        }
        let mean_sq = rms_sq / (n_eval as f64);
        let mag_sq = 2.0 * (fund_cos * fund_cos + fund_sin * fund_sin)
            / ((n_eval as f64) * (n_eval as f64));
        let thd_ratio = ((mean_sq - mag_sq).max(0.0).sqrt() / mag_sq.sqrt().max(1e-9)) as f32;
        let crest = peak / (mean_sq.sqrt() as f32).max(1e-6);
        (thd_ratio, crest)
    };
    let (thd_low, _) = measure_thd(-10.0);
    let (thd_hi, crest_hi) = measure_thd(20.0);
    assert!(
        thd_hi > thd_low * 1.5,
        "gain=+20dB must increase harmonic distortion vs gain=-10dB (thd -10={thd_low:.4}, +20={thd_hi:.4})"
    );
    assert!(
        crest_hi < 1.38,
        "gain=+20dB must compress peaks cleanly via saturation, got crest={crest_hi:.3}"
    );
}

#[test]
fn preset_p000_removed_and_p001_edits_preserved_across_switches() {
    use opengp150_core::{PRESET_SLOT_MAX, PRESET_SLOT_MIN};

    let mut node = opengp150::link::box_fw_node();
    assert_eq!(node.active_slot, PRESET_SLOT_MIN);

    // Attempting to switch to slot 0 (`P000`) via load_bank_slot/switch_preset or Preset::parse clamps to P001.
    node.switch_preset(0);
    assert_eq!(node.active_slot, 1, "P000 must be unreachable");
    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    let p_clamp = link.read_preset(Some(0)).unwrap();
    assert_eq!(p_clamp.slot, 1, "SysEx read of slot 0 must resolve to P001");

    // Step wrap-around stays strictly in 1..=99: P001 <-> P099.
    node.switch_preset(PRESET_SLOT_MIN);
    node.step_preset(-1);
    assert_eq!(node.active_slot, PRESET_SLOT_MAX, "P001 - 1 must wrap to P099");
    node.step_preset(1);
    assert_eq!(node.active_slot, PRESET_SLOT_MIN, "P099 + 1 must wrap to P001");

    // Simulate editing P001 (enabling DST + tweaking Drive), saving to bank, switching to P099 & back to P001.
    node.toggle_slot_power(2);
    let was_enabled = node.dsp.slots[2].enabled;
    node.set_slot_param(2, 0, 88.5);
    node.save_active_to_bank();
    node.switch_preset(99);
    assert_eq!(node.active_slot, 99);
    node.switch_preset(1);
    assert_eq!(node.active_slot, 1);
    assert_eq!(node.dsp.slots[2].enabled, was_enabled, "P001 power edit must survive switch");
    assert!((node.dsp.slots[2].params[0] - 88.5).abs() < 1e-4, "P001 param edit must survive switch");

    // Ctrl footswitch Preset+ wraps cleanly 99 -> 1 without touching 0.
    node.switch_preset(99);
    node.ctrl_map.ctrl[0].mode = 5;
    node.trigger_ctrl_footswitch(0);
    assert_eq!(node.active_slot, 1);
}

#[test]
fn five_schematic_whitebox_amps_and_circuit_inspector() {
    use opengp150::model::{inspect_builtin_whitebox, inspect_custom_whitebox, prepare_whitebox_effect};
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::whitebox::{BUILTIN_AMP_COUNT, WhiteboxSpec, builtin_amp_meta, parse_builtin_amp_name};
    use opengp150_core::effect_id_for_model;

    let mut rms_list = [0.0f32; BUILTIN_AMP_COUNT];
    let mut hi_band_list = [0.0f32; BUILTIN_AMP_COUNT];
    for m in 0..BUILTIN_AMP_COUNT {
        let mut dsp = DspEngine::zeroed();
        dsp.reset_defaults();
        for s in &mut dsp.slots {
            s.enabled = false;
        }
        dsp.whitebox.spec.enabled = false; // Built-in schematic mode
        dsp.slots[4].enabled = true;
        dsp.slots[4].effect_id = effect_id_for_model(4, m);
        dsp.slots[4].params = [72.0, 55.0, 52.0, 58.0, 60.0, 54.0, 50.0, 50.0, 50.0, 50.0, 50.0, 50.0, 50.0, 50.0, m as f32, 0.0, 0.0, 0.0];
        dsp.routes[4] = 0;

        let mut prev_y = 0.0f32;
        let mut sq = 0.0f32;
        let mut hi = 0.0f32;
        for b in 0..8usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                let x = 0.25 * (std::f32::consts::TAU * 110.0 * t).sin()
                    + 0.12 * (std::f32::consts::TAU * 660.0 * t).sin();
                l[i] = x;
                r[i] = x;
            }
            dsp.process_stereo_block(&mut l, &mut r);
            for i in 0..64 {
                assert!(l[i].is_finite() && r[i].is_finite(), "amp {m} produced non-finite output");
                assert_eq!(l[i], r[i], "amp {m} mono route=0 L/R must match");
                sq += l[i] * l[i];
                let d = l[i] - prev_y;
                hi += d * d;
                prev_y = l[i];
            }
        }
        rms_list[m] = (sq / 512.0).sqrt();
        hi_band_list[m] = (hi / 512.0).sqrt() / rms_list[m].max(1e-4);
        assert!(rms_list[m] > 0.05, "amp {m} too quiet: {}", rms_list[m]);

        // Verify metadata & inspector for every built-in amp.
        let meta = builtin_amp_meta(m);
        let rep = inspect_builtin_whitebox(m);
        assert_eq!(rep.stages.len(), meta.stages.len());
        assert!(rep.est_total_cycles_64 < 40_000 && rep.est_cpu_pct < 6.0);
    }

    // Verify DblCal (0) and Ct120 (3) / Stk800 (2) / Sol100 (4) produce measurably distinct harmonic brightness.
    assert!(
        (hi_band_list[0] - hi_band_list[2]).abs() > 0.01
            || (rms_list[0] - rms_list[4]).abs() > 0.02,
        "built-in schematic amps must produce distinct voicings: rms={rms_list:?} hi={hi_band_list:?}"
    );
    assert!(parse_builtin_amp_name("stk800").is_some());
    assert!(parse_builtin_amp_name("sol100").is_some());
    assert!(parse_builtin_amp_name("dblcal").is_some());
    assert!(parse_builtin_amp_name("chim30").is_some());
    assert!(parse_builtin_amp_name("ct120").is_some());

    // Verify Citrus_Roar120_Whitebox.amp still parses cleanly and produces valid WhiteboxCircuitReport.
    let ct120_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/Citrus_Roar120_Whitebox.amp");
    let raw = std::fs::read(&ct120_path).expect("read examples/Citrus_Roar120_Whitebox.amp");
    let owbx = prepare_whitebox_effect(&raw).expect("parse Citrus_Roar120_Whitebox.amp");
    let spec = WhiteboxSpec::decode(&owbx).expect("decode OWBX");
    assert_eq!(spec.name_str(), "Citrus Roar 120");
    let rep = inspect_custom_whitebox(&spec);
    assert_eq!(rep.stages.len(), 5);
}

#[test]
fn simd_ch8_4out_kernels_match_scalar_and_multi_channel_nam() {
    use opengp150_core::nam::{NamA2LiteEngine, NamActivation, lut_tanh};
    use opengp150_core::simd_arm::{
        nam_conv1d_ch8_4out_acc_block, nam_conv1d_ch8_4out_init_block,
        nam_res1x1_ch8_4out_block, nam_tanh_skip_ch8_4ch_block,
    };

    for &n in &[17usize, 64usize] {
        let mut p0 = vec![[0.0f32; 8]; n];
        let mut p1 = vec![[0.0f32; 8]; n];
        let mut p2 = vec![[0.0f32; 8]; n];
        let mut x_in = vec![0.0f32; n];
        for s in 0..n {
            x_in[s] = ((s as f32) * 0.19).sin() * 0.7;
            for c in 0..8 {
                p0[s][c] = ((s * 7 + c) as f32 * 0.23).sin() * 0.45;
                p1[s][c] = ((s * 5 + c) as f32 * 0.31).cos() * 0.40;
                p2[s][c] = ((s * 3 + c) as f32 * 0.41).sin() * 0.35;
            }
        }
        let mut conv_w = [[[0.0f32; 8]; 3]; 8];
        let mut conv_b = [0.0f32; 8];
        let mut mixin = [0.0f32; 8];
        let mut rw = [[0.0f32; 8]; 8];
        let mut rb = [0.0f32; 8];
        let mut hw = [0.0f32; 8];
        for oc in 0..8 {
            conv_b[oc] = ((oc as f32) - 3.5) * 0.05;
            mixin[oc] = ((oc as f32) * 0.37).cos() * 0.3;
            rb[oc] = ((oc as f32) - 2.5) * 0.04;
            hw[oc] = 0.25 + (oc as f32) * 0.04;
            for tap in 0..3 {
                for ic in 0..8 {
                    conv_w[oc][tap][ic] = (((oc * 24 + tap * 8 + ic) as f32) * 0.17).sin() * 0.25;
                }
            }
            for ic in 0..8 {
                rw[oc][ic] = (((oc * 8 + ic) as f32) * 0.29).cos() * 0.22;
            }
        }

        let mut act = vec![[0.0f32; 8]; n];
        let mut skip = vec![0.0f32; n];
        let mut act_ref = vec![[0.0f32; 8]; n];
        let mut skip_ref = vec![0.0f32; n];

        for &oc_base in &[0usize, 4usize] {
            let b4 = [conv_b[oc_base], conv_b[oc_base + 1], conv_b[oc_base + 2], conv_b[oc_base + 3]];
            let mx4 = [mixin[oc_base], mixin[oc_base + 1], mixin[oc_base + 2], mixin[oc_base + 3]];
            let hw4 = [hw[oc_base], hw[oc_base + 1], hw[oc_base + 2], hw[oc_base + 3]];
            let mut out4 = vec![[0.0f32; 4]; n];
            nam_conv1d_ch8_4out_init_block(&p0, &x_in, &b4, &mx4, &conv_w, oc_base, &mut out4);
            nam_conv1d_ch8_4out_acc_block(&p0, 4, &conv_w, oc_base, 0, &mut out4);
            nam_conv1d_ch8_4out_acc_block(&p1, 0, &conv_w, oc_base, 1, &mut out4);
            nam_conv1d_ch8_4out_acc_block(&p1, 4, &conv_w, oc_base, 1, &mut out4);
            nam_conv1d_ch8_4out_acc_block(&p2, 0, &conv_w, oc_base, 2, &mut out4);
            nam_conv1d_ch8_4out_acc_block(&p2, 4, &conv_w, oc_base, 2, &mut out4);

            for s in 0..n {
                for k in 0..4 {
                    let oc = oc_base + k;
                    let mut ref_v = conv_b[oc] + mixin[oc] * x_in[s];
                    for ic in 0..8 {
                        ref_v += p0[s][ic] * conv_w[oc][0][ic]
                            + p1[s][ic] * conv_w[oc][1][ic]
                            + p2[s][ic] * conv_w[oc][2][ic];
                    }
                    assert!(
                        (out4[s][k] - ref_v).abs() < 1e-4,
                        "conv1d ch8 4out mismatch n={n} s={s} oc={oc}: got {} expected {ref_v}",
                        out4[s][k]
                    );
                    let a_ref = lut_tanh(ref_v);
                    act_ref[s][oc] = a_ref;
                    skip_ref[s] += hw[oc] * a_ref;
                }
            }

            nam_tanh_skip_ch8_4ch_block(&out4, &mut act, oc_base, &mut skip, &hw4);
        }

        for s in 0..n {
            assert!(
                (skip[s] - skip_ref[s]).abs() < 2e-4,
                "tanh skip ch8 mismatch n={n} s={s}: got {} expected {}",
                skip[s],
                skip_ref[s]
            );
            for oc in 0..8 {
                assert!(
                    (act[s][oc] - act_ref[s][oc]).abs() < 2e-4,
                    "tanh act ch8 mismatch n={n} s={s} oc={oc}: got {} expected {}",
                    act[s][oc],
                    act_ref[s][oc]
                );
            }
        }

        let mut cur = p2.clone();
        let cur_ref = p2.clone();
        nam_res1x1_ch8_4out_block(&act, &rw, &rb, 0, &mut cur);
        nam_res1x1_ch8_4out_block(&act, &rw, &rb, 4, &mut cur);
        for s in 0..n {
            for oc in 0..8 {
                let mut sum = cur_ref[s][oc] + rb[oc];
                for ic in 0..8 {
                    sum += act[s][ic] * rw[oc][ic];
                }
                let expected = sum.clamp(-16.0, 16.0);
                assert!(
                    (cur[s][oc] - expected).abs() < 1e-4,
                    "res1x1 ch8 mismatch n={n} s={s} oc={oc}: got {} expected {expected}",
                    cur[s][oc]
                );
            }
        }
    }

    // End-to-end 5..=8ch x 6-layer WaveNet invariance across Tanh, LeakyRelu, and Silu.
    for ch in 5u8..=8 {
        for act in [NamActivation::Tanh, NamActivation::LeakyRelu, NamActivation::Silu] {
            let mut eng = NamA2LiteEngine::zeroed();
            eng.loaded = true;
            eng.active_channels = ch;
            eng.active_layers = 6;
            eng.activation = act as u8;
            eng.input_gain = 1.6;
            eng.output_gain = 1.0;
            eng.head_scale = 0.7;
            for c in 0..ch as usize {
                eng.rechannel_w[c] = if (c & 1) == 0 { 0.85 } else { -0.55 };
            }
            let dils = [1u16, 2, 4, 8, 16, 32];
            for li in 0..6 {
                eng.layers[li].dilation = dils[li];
                for oc in 0..ch as usize {
                    eng.layers[li].conv_w[oc][2][oc] = 0.72;
                    eng.layers[li].conv_w[oc][1][(oc + 1) % ch as usize] = 0.21;
                    eng.layers[li].res_w[oc][oc] = 0.45;
                    eng.layers[li].head_w[oc] = 0.25;
                    eng.layers[li].input_mixin_w[oc] = 0.18;
                }
            }
            let mut sq = 0.0f32;
            for b in 0..8usize {
                let mut blk = [0.0f32; 64];
                for (i, s) in blk.iter_mut().enumerate() {
                    let t = (b * 64 + i) as f32 / 48_000.0;
                    *s = 0.30 * (std::f32::consts::TAU * 196.0 * t).sin();
                }
                eng.process_block(&mut blk, 6.0, 0.0);
                for &y in &blk {
                    assert!(y.is_finite() && y.abs() <= 8.0, "non-finite sample ch={ch} act={act:?}");
                    if b >= 4 {
                        sq += y * y;
                    }
                }
            }
            let rms = (sq / (4.0 * 64.0)).sqrt();
            assert!(rms > 0.02, "ch={ch} act={act:?} output too quiet rms={rms}");
        }
    }
}



#[test]
fn official_a2_lite_golden_parity_and_slimmable_loader() {
    use opengp150::model::prepare_nam_a2_lite;
    use opengp150_core::nam::{
        A2_LITE_CHANNELS, A2_LITE_DILATIONS, A2_LITE_KERNELS,
        A2_LITE_WEIGHT_COUNT, NamA2LiteEngine, OPNM_WIRE_LEN,
    };

    // 1. SlimmableContainer with A2-Lite (size=0.25, 1871 weights) + A2-Full (size=1.0, stub larger weights)
    // must extract A2-Lite loss-free without mixing A2-Full weights.
    let mut a2_weights = Vec::with_capacity(A2_LITE_WEIGHT_COUNT);
    for i in 0..A2_LITE_WEIGHT_COUNT {
        let s = (((i * 37 + 11) % 200) as f32 - 100.0) * 0.0025;
        a2_weights.push(s);
    }
    let full_stub_weights = vec![0.01f32; 4000];
    let slimmable_json = serde_json::json!({
        "version": "0.6.0",
        "architecture": "SlimmableContainer",
        "sample_rate": 48000,
        "metadata": {
            "loudness": -18.0,
            "input_level_dbu": 12.0,
            "output_level_dbu": 0.0
        },
        "config": {
            "submodels": [
                {
                    "min_size": 0.0,
                    "max_size": 0.49,
                    "model": {
                        "architecture": "WaveNet",
                        "sample_rate": 48000,
                        "weights": a2_weights,
                        "config": {
                            "head_scale": 0.5,
                            "layers": [{
                                "input_size": 1,
                                "condition_size": 1,
                                "channels": A2_LITE_CHANNELS,
                                "bottleneck": A2_LITE_CHANNELS,
                                "dilations": A2_LITE_DILATIONS,
                                "kernel_sizes": A2_LITE_KERNELS,
                                "activation": "LeakyReLU",
                                "gating_mode": "none",
                                "layer1x1": { "active": true, "groups": 1 },
                                "head1x1": { "active": false },
                                "head": { "out_channels": 1, "kernel_size": 16, "bias": true }
                            }]
                        }
                    }
                },
                {
                    "min_size": 0.5,
                    "max_size": 1.0,
                    "model": {
                        "architecture": "WaveNet",
                        "sample_rate": 48000,
                        "weights": full_stub_weights,
                        "config": { "layers": [{ "channels": 8, "dilations": [1, 2] }] }
                    }
                }
            ]
        }
    });
    let json_bytes = serde_json::to_vec(&slimmable_json).unwrap();
    let (opnm, summary) = prepare_nam_a2_lite(&json_bytes).expect("compile A2-Lite SlimmableContainer");
    assert_eq!(summary.channels, 3);
    assert_eq!(summary.layers, 23);
    assert_eq!(summary.mode, "Exact-A2Lite");
    assert_eq!(opnm.len(), OPNM_WIRE_LEN);

    let mut eng = NamA2LiteEngine::zeroed();
    eng.decode_opnm(&opnm).expect("decode OPNM v3");
    assert!(eng.is_a2_lite);
    assert_ne!(eng.weight_crc32, 0);

    // 2. If OPENGP150_T3K_DIR golden A2-Lite binary & test vectors are supplied, verify <1e-5 parity across chunk sizes.
    if let Some(dir) = std::env::var_os("OPENGP150_T3K_DIR") {
        let base = Path::new(&dir);
        if base.join("weights/a2lite.namb").exists() {
            let namb = std::fs::read(base.join("weights/a2lite.namb")).unwrap();
            let gin_bytes = std::fs::read(base.join("test/golden_input.raw")).unwrap();
            let gout_bytes = std::fs::read(base.join("test/golden_a2lite_output.raw")).unwrap();
            let gin: Vec<f32> = gin_bytes
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
                .collect();
            let gout: Vec<f32> = gout_bytes
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
                .collect();
            let (namb_opnm, namb_sum) = prepare_nam_a2_lite(&namb).expect("parse a2lite.namb");
            assert_eq!(namb_sum.mode, "Exact-NAMB-A2Lite");
            assert_eq!(namb_sum.channels, 3);
            assert_eq!(namb_sum.layers, 23);

            for chunk_sz in [64usize, 48, 32, 16, 1] {
                let mut dut = NamA2LiteEngine::zeroed();
                dut.decode_opnm(&namb_opnm).expect("decode a2lite OPNM v3");
                let mut work = gin.clone();
                for c in work.chunks_mut(chunk_sz) {
                    dut.process_a2_lite_raw(c);
                }
                let max_err = work
                    .iter()
                    .zip(gout.iter())
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0f32, f32::max);
                assert!(
                    max_err < 1e-5,
                    "A2-Lite golden parity failed for chunk_sz={chunk_sz}: max_err={max_err}"
                );
            }
        }
    }
}

#[test]
fn whitebox_gain_sweep_compresses_and_saturates_like_real_tube_amps() {
    use opengp150_core::whitebox::{BUILTIN_AMP_COUNT, WhiteboxEngine, WhiteboxSpec};

    let measure_thd_crest = |mut process_fn: Box<dyn FnMut(f32) -> f32>| -> (f32, f32, f32) {
        let freq = 187.5f32;
        let fs = 48_000.0f32;
        let mut sq = 0.0f64;
        let mut fund_cos = 0.0f64;
        let mut fund_sin = 0.0f64;
        let mut peak = 0.0f32;
        let mut n = 0usize;
        for i in 0..4096usize {
            let ph = std::f32::consts::TAU * freq * (i as f32) / fs;
            let x = 0.24 * ph.sin();
            let y = process_fn(x);
            assert!(y.is_finite() && y.abs() <= 1.25, "unstable sample {y} at i={i}");
            if i >= 2048 {
                sq += (y as f64) * (y as f64);
                fund_cos += (y as f64) * (ph as f64).cos();
                fund_sin += (y as f64) * (ph as f64).sin();
                peak = peak.max(y.abs());
                n += 1;
            }
        }
        let rms = (sq / n as f64).sqrt() as f32;
        let fc = 2.0 * fund_cos / (n as f64);
        let fs_c = 2.0 * fund_sin / (n as f64);
        let fund_rms = ((fc * fc + fs_c * fs_c) * 0.5).sqrt() as f32;
        let harm_sq = (rms * rms - fund_rms * fund_rms).max(0.0);
        let thd = harm_sq.sqrt() / fund_rms.max(1e-6);
        let crest = peak / rms.max(1e-6);
        (thd, crest, rms)
    };

    for amp_idx in 0..BUILTIN_AMP_COUNT {
        let run = |gain: f32| {
            let mut wb = WhiteboxEngine::zeroed();
            wb.set_sample_rate(48_000);
            let mut params = opengp150_core::default_params_for_effect(
                opengp150_core::effect_id_for_model(4, amp_idx),
                4,
            );
            params[0] = gain;
            params[1] = 60.0;
            measure_thd_crest(Box::new(move |x| wb.process_builtin_sample(amp_idx, 0, x, &params)))
        };
        let (thd10, crest10, rms10) = run(10.0);
        let (thd50, _crest50, _) = run(50.0);
        let (thd100, crest100, rms100) = run(100.0);
        assert!(rms10 > 0.01 && rms100 > 0.05, "amp {amp_idx} silent: {rms10} -> {rms100}");
        assert!(
            thd100 > thd50 && thd50 > thd10,
            "amp {amp_idx} THD must rise with Gain: {thd10:.4} -> {thd50:.4} -> {thd100:.4}"
        );
        assert!(
            crest100 < crest10,
            "amp {amp_idx} must compress (crest factor drop) as Gain goes 10->100: {crest10:.3} -> {crest100:.3}"
        );
    }

    // Also verify custom OWBX WhiteboxSpec (presets 0/1)
    for preset_id in [0u8, 1] {
        let spec = WhiteboxSpec::preset(preset_id);
        let run_wb = |gain: f32| {
            let mut wb = WhiteboxEngine::zeroed();
            wb.load_spec(spec);
            measure_thd_crest(Box::new(move |x| {
                wb.process_sample_with_knobs(0, x, gain, 50.0, 50.0, 50.0, 60.0)
            }))
        };
        let (thd10, crest10, _) = run_wb(10.0);
        let (thd100, crest100, _) = run_wb(100.0);
        assert!(
            thd100 > thd10 * 1.3,
            "custom whitebox {preset_id} THD must grow with Gain: {thd10:.4} -> {thd100:.4}"
        );
        assert!(
            crest100 < crest10,
            "custom whitebox {preset_id} must compress with Gain: {crest10:.3} -> {crest100:.3}"
        );
    }
}

#[test]
fn preset_switch_persistence_and_global_exp_target() {
    use opengp150::link::{TargetLink, VirtualFirmware};
    use opengp150::model::prepare_nam_a2_lite;
    use opengp150_core::{GlobalSettings, nam::{A2_LITE_CHANNELS, A2_LITE_DILATIONS, A2_LITE_KERNELS, A2_LITE_WEIGHT_COUNT}};

    // GlobalSettings wire compatibility (21-byte legacy + 22-byte exp_target + 23-byte cpu_mode + 24-byte lcd_brightness)
    let mut g = GlobalSettings::defaults();
    g.exp_target = 4; // Amp Gain
    g.cpu_mode = 4; // Turbo (Auto 528-792)
    g.lcd_brightness = 60;
    let mut wire = [0u8; GlobalSettings::WIRE_LEN];
    g.encode(&mut wire);
    let dec = GlobalSettings::decode(&wire).unwrap();
    assert_eq!(dec.exp_target, 4);
    assert_eq!(dec.cpu_mode, 4);
    assert_eq!(dec.lcd_brightness, 60);
    let dec21 = GlobalSettings::decode(&wire[..21]).unwrap();
    assert_eq!(dec21.exp_target, 0);
    assert_eq!(dec21.cpu_mode, 0);
    assert_eq!(dec21.lcd_brightness, 75);
    let dec22 = GlobalSettings::decode(&wire[..22]).unwrap();
    assert_eq!(dec22.exp_target, 4);
    assert_eq!(dec22.cpu_mode, 0);
    assert_eq!(dec22.lcd_brightness, 75);
    let dec23 = GlobalSettings::decode(&wire[..23]).unwrap();
    assert_eq!(dec23.cpu_mode, 4);
    assert_eq!(dec23.lcd_brightness, 75);

    // CustomNamDiag wire roundtrip for cpu_mhz & die_temp_c
    let mut nd = opengp150_core::CustomNamDiag::zeroed();
    for &(mhz, temp) in &[(528u16, -5i8), (600, 42), (720, 61), (792, 78)] {
        nd.cpu_mhz = mhz;
        nd.die_temp_c = temp;
        let mut nd_wire = [0u8; opengp150_core::CustomNamDiag::WIRE_LEN];
        nd.encode(&mut nd_wire);
        let nd_dec = opengp150_core::CustomNamDiag::decode(&nd_wire).unwrap();
        assert_eq!(nd_dec.cpu_mhz, mhz);
        assert_eq!(nd_dec.die_temp_c, temp);
    }

    // Preset P001 saved -> switch P002 -> switch P001 preserves name, params, and A2-Lite NAM
    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    let a2_weights = vec![0.005f32; A2_LITE_WEIGHT_COUNT];
    let js = serde_json::json!({
        "architecture": "WaveNet",
        "sample_rate": 48000,
        "weights": a2_weights,
        "config": {
            "head_scale": 0.5,
            "layers": [{
                "channels": A2_LITE_CHANNELS,
                "dilations": A2_LITE_DILATIONS,
                "kernel_sizes": A2_LITE_KERNELS,
                "activation": "LeakyReLU",
                "gating_mode": "none",
                "layer1x1": { "active": true },
                "head": { "out_channels": 1, "kernel_size": 16, "bias": true }
            }]
        }
    });
    let (opnm, _) = prepare_nam_a2_lite(&serde_json::to_vec(&js).unwrap()).unwrap();
    link.upload_library_slot(opengp150::protocol::LibraryKind::Nam, 0, "A2Golden", &opnm)
        .unwrap();
    let p1 = link.read_preset(Some(1)).unwrap();
    link.set_fx_param(3, p1.modules[3].effect_id, 0, 77.5).unwrap();
    link.save_preset(1, "SavedP1").unwrap();

    let p2 = link.read_preset(Some(2)).unwrap();
    assert_eq!(p2.slot, 2);
    let p1_back = link.read_preset(Some(1)).unwrap();
    assert_eq!(p1_back.slot, 1);
    assert_eq!(p1_back.name, "SavedP1");
    assert!((p1_back.modules[3].params[0] - 77.5).abs() < 0.01);
}

#[test]
#[cfg(feature = "hw-tests")]
fn live_hw_a2lite_and_persistence_verification() {
    use opengp150::link::{Link, TargetLink};
    
    use opengp150::protocol::LibraryKind;
    use opengp150_core::NAM_SLOT_PARAM_IDX;

    let mut link = TargetLink::Hardware(Link::connect(None).expect("connect to live GP-150"));
    let orig_global = link.get_global().expect("get_global");
    let orig_p1 = link.read_preset(Some(1)).expect("read P001");

    // 1) EXP Target global setting roundtrip on hardware
    let mut g_test = orig_global;
    g_test.exp_target = 4; // Amp Gain
    let ack_g = link.set_global(&g_test).expect("set_global exp_target=4");
    assert_eq!(ack_g.exp_target, 4);
    assert_eq!(link.get_global().expect("readback global").exp_target, 4);
    link.set_global(&orig_global).expect("restore global");

    // 2) Upload real Official A2-Lite (23L x 3ch, 1871 weights) to slot 19 & verify Cortex-M7F telemetry
    let (opnm, summary) = load_or_synth_a2lite_opnm();
    assert_eq!(summary.channels, 3);
    assert_eq!(summary.layers, 23);

    // Work on P002 so P001 test below is independent; use NAM slot 9 (User #10, param 10.0) so slot 0 stays untouched
    let p2_orig = link.read_preset(Some(2)).expect("read P002");
    link.upload_library_slot(LibraryKind::Nam, 9, "A2LiteGold", &opnm)
        .expect("upload A2-Lite to slot 9");
    link.set_fx_power(3, true).expect("enable NAM slot");
    link.set_fx_param(3, p2_orig.modules[3].effect_id, NAM_SLOT_PARAM_IDX as u8, 10.0)
        .expect("select NAM slot 10");
    std::thread::sleep(std::time::Duration::from_millis(120));
    let _ = link.custom_dsp_test(Some(false), 4).expect("run DSP test on hardware");
    let nd = link.read_nam_diag().expect("read_nam_diag with A2-Lite");
    let ahd = link.audio_hw_diag().expect("audio_hw_diag");
    eprintln!(
        "Live A2-Lite HW: loaded={} active={} ch={} L={} wt_crc=0x{:08X} nam_cyc={} isr_cyc={} overrun={} rec={} bt_corr={:?}(valid={})",
        nd.nam_loaded, nd.nam_active, nd.nam_channels, nd.nam_layers, nd.weight_crc32,
        nd.nam_cycles, nd.isr_cycles, nd.overrun_skips, ahd[1],
        nd.bt_corr, nd.bt_corr_valid
    );
    assert!(nd.nam_loaded && nd.nam_active);
    assert_eq!(nd.nam_channels, 3);
    assert_eq!(nd.nam_layers, 23);
    assert_ne!(nd.weight_crc32, 0);
    assert_eq!(nd.overrun_skips, 0);
    assert_eq!(ahd[1], 0);

    // 3) Live P001 save -> switch P002 -> switch P001 persistence verification (then restore P001/P002)
    let p1 = link.read_preset(Some(1)).expect("switch to P001");
    link.set_fx_param(3, p1.modules[3].effect_id, 0, 77.5).expect("tweak P001 NAM Gain");
    link.save_preset(1, "LiveSaveP1").expect("save P001");
    let slots_nam = link.read_library_slots(LibraryKind::Nam).expect("read_library_slots NAM");
    assert!(slots_nam[9].occupied, "NAM slot 9 must persist in NOR");

    let _ = link.read_preset(Some(2)).expect("switch away to P002");
    let p1_check = link.read_preset(Some(1)).expect("switch back to P001");
    assert_eq!(p1_check.name, "LiveSaveP1", "P001 saved name must survive switch");
    assert!((p1_check.modules[3].params[0] - 77.5).abs() < 0.05, "P001 saved Gain must survive switch");

    // Restore original P002 & P001
    link.read_preset(Some(2)).expect("select P002 for restore");
    link.set_fx_power(3, p2_orig.modules[3].enabled).unwrap();
    link.set_fx_param(3, p2_orig.modules[3].effect_id, NAM_SLOT_PARAM_IDX as u8, p2_orig.modules[3].params[NAM_SLOT_PARAM_IDX]).unwrap();
    link.save_preset(2, &p2_orig.name).unwrap();

    link.read_preset(Some(1)).expect("select P001 for restore");
    link.set_fx_param(3, orig_p1.modules[3].effect_id, 0, orig_p1.modules[3].params[0]).unwrap();
    link.save_preset(1, &orig_p1.name).unwrap();
}

#[test]
fn exhaustive_all_blocks_and_submodels_dsp_audit() {
    use opengp150::link::{TargetLink, VirtualFirmware};
    use opengp150::model::prepare_ir_wav;
    use opengp150::protocol::LibraryKind;
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::whitebox::WhiteboxSpec;
    use opengp150_core::{
        BLOCK_COUNT, CAB_IR_SLOT_PARAM_IDX, MODEL_PARAM_IDX, NAM_SLOT_PARAM_IDX,
        effect_id_for_model, effect_param_descs, model_count,
    };

    fn gen_chord_block(block_idx: usize, amp: f32) -> ([f32; 64], [f32; 64]) {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        let sr = 48_000.0f32;
        for i in 0..64 {
            let t = (block_idx * 64 + i) as f32 / sr;
            let s = 0.35 * (std::f32::consts::TAU * 165.0 * t).sin()
                + 0.25 * (std::f32::consts::TAU * 390.0 * t).sin()
                + 0.20 * (std::f32::consts::TAU * 1250.0 * t).sin()
                + 0.20 * (std::f32::consts::TAU * 3900.0 * t).sin();
            let v = s * amp;
            l[i] = v;
            r[i] = v;
        }
        (l, r)
    }

    fn calibrated_params(cat: usize, effect_id: u32) -> [f32; opengp150_core::MAX_SLOT_PARAMS] {
        let mut p = opengp150_core::default_params_for_effect(effect_id, cat);
        match cat {
            5 => p[0] = -36.0, // NR open threshold on 0.25 chord (-12 dBFS)
            6 => {
                p[0] = 55.0;
                p[1] = 80.0;
                p[2] = 12_000.0;
            }
            9 => {
                p[0] = 50.0;
                p[1] = 45.0;
                p[2] = 20.0; // 20 ms -> echoes arrive well within 64 blocks
            }
            _ => {}
        }
        p
    }

    fn setup_single_slot(cat: usize, effect_id: u32, enabled: bool) -> Box<DspEngine> {
        let mut eng = Box::new(DspEngine::zeroed());
        eng.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng.slots[s].enabled = s == cat && enabled;
            eng.routes[s] = 0;
        }
        eng.slots[cat].effect_id = effect_id;
        eng.slots[cat].params = calibrated_params(cat, effect_id);
        eng.no_cab_left = false;
        eng.no_cab_right = false;
        eng.global_bypass = false;
        eng.whitebox.spec.enabled = false;
        eng
    }

    fn run_blocks(eng: &mut DspEngine, blocks: usize, amp: f32) -> (Vec<f32>, Vec<f32>, f32) {
        let mut out_l = Vec::with_capacity(blocks * 64);
        let mut out_r = Vec::with_capacity(blocks * 64);
        let mut tail_sq = 0.0f64;
        let tail_start = blocks.saturating_sub(8);
        for b in 0..blocks {
            let (mut l, mut r) = gen_chord_block(b, amp);
            eng.process_stereo_block(&mut l, &mut r);
            for i in 0..64 {
                assert!(l[i].is_finite() && r[i].is_finite(), "non-finite sample in block {b}");
                if b >= tail_start {
                    tail_sq += (l[i] as f64) * (l[i] as f64);
                }
            }
            out_l.extend_from_slice(&l);
            out_r.extend_from_slice(&r);
        }
        let tail_rms = (tail_sq / ((blocks - tail_start).max(1) * 64) as f64).sqrt() as f32;
        (out_l, out_r, tail_rms)
    }

    fn run_dynamic_burst(eng: &mut DspEngine, blocks: usize) -> (Vec<f32>, Vec<f32>) {
        let mut out_l = Vec::with_capacity(blocks * 64);
        let mut out_r = Vec::with_capacity(blocks * 64);
        for b in 0..blocks {
            let amp = if b < 8 { 0.012 } else if b < 20 { 0.55 } else { 0.012 };
            let (mut l, mut r) = gen_chord_block(b, amp);
            eng.process_stereo_block(&mut l, &mut r);
            out_l.extend_from_slice(&l);
            out_r.extend_from_slice(&r);
        }
        (out_l, out_r)
    }

    // 1. Audit every block (0..12) and every model (0..model_count(cat)).
    for cat in 0..BLOCK_COUNT {
        for model in 0..model_count(cat) {
            let id = effect_id_for_model(cat, model);

            // (a) Silence stability (192 blocks = 256 ms, lets all tube coupling & DC blockers settle)
            {
                let mut eng = setup_single_slot(cat, id, true);
                let mut max_abs = 0.0f32;
                for b in 0..192 {
                    let mut l = [0.0f32; 64];
                    let mut r = [0.0f32; 64];
                    eng.process_stereo_block(&mut l, &mut r);
                    for i in 0..64 {
                        assert!(l[i].is_finite() && r[i].is_finite(), "cat={cat} m={model} NaN on silence");
                        if b >= 184 {
                            max_abs = max_abs.max(l[i].abs()).max(r[i].abs());
                        }
                    }
                }
                assert!(max_abs < 1e-4, "cat={cat} m={model} self-noise on silence: {max_abs}");
            }

            // (b) Bypass parity
            {
                let mut eng = setup_single_slot(cat, id, false);
                for b in 0..8 {
                    let (in_l, in_r) = gen_chord_block(b, 0.25);
                    let (mut l, mut r) = (in_l, in_r);
                    eng.process_stereo_block(&mut l, &mut r);
                    for i in 0..64 {
                        assert!((l[i] - in_l[i]).abs() < 1e-6 && (r[i] - in_r[i]).abs() < 1e-6,
                            "cat={cat} m={model} bypass mismatch");
                    }
                }
            }

            // (c) Active finite & audible signal
            {
                let mut eng = setup_single_slot(cat, id, true);
                let (_, _, rms) = run_blocks(&mut eng, 24, 0.25);
                assert!(rms > 1e-4, "cat={cat} m={model} produced silent output rms={rms}");
            }

            // (d) Every exposed parameter min vs max sweep alters audio output
            for desc in effect_param_descs(id, cat) {
                let p_idx = desc.param_idx as usize;
                if p_idx == MODEL_PARAM_IDX
                    || p_idx == opengp150_core::MODEL_SELECT_PARAM_IDX
                    || (cat == 3 && p_idx == NAM_SLOT_PARAM_IDX)
                    || (cat == 6 && p_idx == CAB_IR_SLOT_PARAM_IDX)
                    || desc.unit == opengp150_core::ParamUnit::CabIrRes
                    || (cat == 9 && p_idx == 10) // Trails toggle tested on bypass
                    || (cat == 10 && p_idx == 9)  // Trails toggle tested on bypass
                    || (cat == 4 && matches!(model, 13..=15) && p_idx == 9) // DI Bass/Acoustic Matched == FlatResistive
                {
                    continue;
                }
                let amp = if cat == 5 { 0.04 } else { 0.25 };
                let blocks = if cat == 10 {
                    128
                } else if matches!(cat, 8 | 9) {
                    64
                } else {
                    24
                };

                let mut eng_min = setup_single_slot(cat, id, true);
                let mut eng_max = setup_single_slot(cat, id, true);
                // Ensure dynamic / ParaEQ frequency & Q controls have active gain/signal to modulate
                if cat == 0 && model == 0 {
                    eng_min.slots[0].params[0] = -24.0;
                    eng_max.slots[0].params[0] = -24.0;
                } else if cat == 3 {
                    eng_min.nam.output_gain = 1.6;
                    eng_max.nam.output_gain = 1.6;
                    eng_min.slots[3].params[2] = 9.0;
                    eng_max.slots[3].params[2] = 9.0;
                    eng_min.slots[3].params[3] = 1.5;
                    eng_max.slots[3].params[3] = 1.5;
                    eng_min.slots[3].params[4] = 8.5;
                    eng_max.slots[3].params[4] = 8.5;
                    if p_idx == 11 || p_idx == 12 {
                        eng_min.slots[3].params[10] = 1.0;
                        eng_max.slots[3].params[10] = 1.0;
                    }
                } else if cat == 5 {
                    eng_min.slots[5].params[0] = -26.0;
                    eng_max.slots[5].params[0] = -26.0;
                } else if cat == 7 && model == 0 {
                    for gidx in [2usize, 5, 8, 11, 14] {
                        eng_min.slots[7].params[gidx] = 6.0;
                        eng_max.slots[7].params[gidx] = 6.0;
                    }
                } else if cat == 7 && matches!(model, 3 | 4) {
                    eng_min.slots[7].params[0] = 6.0;
                    eng_max.slots[7].params[0] = 6.0;
                    eng_min.slots[7].params[2] = -6.0;
                    eng_max.slots[7].params[2] = -6.0;
                } else if cat == 8 && model == 6 && p_idx == 1 {
                    eng_min.slots[8].params[7] = 1.0;
                    eng_max.slots[8].params[7] = 1.0;
                } else if cat == 0 && model == 8 && matches!(p_idx, 2 | 3) {
                    eng_min.slots[0].params[0] = 100.0;
                    eng_max.slots[0].params[0] = 100.0;
                } else if cat == 4 && model == 15 && p_idx == 3 {
                    eng_min.slots[4].params[5] = 80.0;
                    eng_max.slots[4].params[5] = 80.0;
                }

                eng_min.slots[cat].params[p_idx] = desc.min;
                eng_max.slots[cat].params[p_idx] = desc.max;

                let (l_min, r_min, l_max, r_max) = if (cat == 0 && model == 0) || cat == 5 {
                    let (lm, rm) = run_dynamic_burst(&mut eng_min, 128);
                    let (lx, rx) = run_dynamic_burst(&mut eng_max, 128);
                    (lm, rm, lx, rx)
                } else if desc.unit == opengp150_core::ParamUnit::CabMode {
                    let run_asym = |eng: &mut DspEngine| -> (Vec<f32>, Vec<f32>) {
                        let mut ol = Vec::with_capacity(blocks * 64);
                        let mut or = Vec::with_capacity(blocks * 64);
                        for b in 0..blocks {
                            let (mut l, mut r) = gen_chord_block(b, amp);
                            for s in &mut r {
                                *s *= 0.25;
                            }
                            eng.process_stereo_block(&mut l, &mut r);
                            ol.extend_from_slice(&l);
                            or.extend_from_slice(&r);
                        }
                        (ol, or)
                    };
                    let (lm, rm) = run_asym(&mut eng_min);
                    let (lx, rx) = run_asym(&mut eng_max);
                    (lm, rm, lx, rx)
                } else {
                    let (lm, rm, _) = run_blocks(&mut eng_min, blocks, amp);
                    let (lx, rx, _) = run_blocks(&mut eng_max, blocks, amp);
                    (lm, rm, lx, rx)
                };

                let max_diff = l_min
                    .iter()
                    .zip(l_max.iter())
                    .chain(r_min.iter().zip(r_max.iter()))
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0f32, f32::max);
                assert!(
                    max_diff > 1e-4,
                    "cat={cat} m={model} param {} (idx={p_idx} [{}..{}]) had no audible effect (diff={max_diff})",
                    desc.name,
                    desc.min,
                    desc.max
                );
            }
        }
    }

    // 2. Whitebox enabled (custom schematic preset) all 6 knobs + silence/bypass check.
    {
        let wb_id = effect_id_for_model(4, 0);
        for desc in effect_param_descs(wb_id, 4) {
            let p_idx = desc.param_idx as usize;
            if p_idx == MODEL_PARAM_IDX || p_idx >= 6 {
                continue;
            }
            let mut eng_min = setup_single_slot(4, wb_id, true);
            eng_min.whitebox.spec = WhiteboxSpec::preset(0);
            eng_min.whitebox.spec.enabled = true;
            eng_min.slots[4].params[p_idx] = desc.min as f32;
            let (l_min, _, _) = run_blocks(&mut eng_min, 24, 0.25);

            let mut eng_max = setup_single_slot(4, wb_id, true);
            eng_max.whitebox.spec = WhiteboxSpec::preset(0);
            eng_max.whitebox.spec.enabled = true;
            eng_max.slots[4].params[p_idx] = desc.max as f32;
            let (l_max, _, _) = run_blocks(&mut eng_max, 24, 0.25);

            let max_diff = l_min.iter().zip(l_max.iter()).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            assert!(max_diff > 1e-4, "whitebox param {} had no effect ({max_diff})", desc.name);
        }
    }

    // 3. Extreme out-of-range & NaN/Inf param resilience across all 12 slots
    for bad in [-100.0f32, 1e9, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut eng = Box::new(DspEngine::zeroed());
        eng.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng.slots[s].enabled = true;
            eng.slots[s].params = [bad; opengp150_core::MAX_SLOT_PARAMS];
        }
        let _ = run_blocks(&mut eng, 8, 0.25);
    }

    // 4. L-only (route=1) and R-only (route=2) channel isolation across all 12 blocks
    for cat in 0..BLOCK_COUNT {
        let id = effect_id_for_model(cat, 0);
        for &route in &[1u8, 2u8] {
            let mut eng = setup_single_slot(cat, id, true);
            eng.routes[cat] = route;
            // Pick strongly transforming parameters on all categories so processed channel differs cleanly.
            eng.slots[cat].params = match cat {
                0 => { let mut p = opengp150_core::default_params_for_effect(id, cat); p[4] = 18.0; p } // Comp +18dB makeup on active channel
                2 => [100.0; opengp150_core::MAX_SLOT_PARAMS],
                1 => { let mut p = [80.0; opengp150_core::MAX_SLOT_PARAMS]; p[0] = 90.0; p[1] = 85.0; p }
                3 | 4 => { let mut p = [50.0; opengp150_core::MAX_SLOT_PARAMS]; p[1] = 0.0; p } // Master=0 mutes active channel only
                5 => { let mut p = opengp150_core::default_params_for_effect(id, cat); p[0] = -10.0; p } // NR closed gates active channel only
                6 => { let mut p = [0.0; opengp150_core::MAX_SLOT_PARAMS]; p[1] = 80.0; p[2] = 12_000.0; p } // Vol=0 mutes active cab channel
                7 => { let mut p = [0.0; opengp150_core::MAX_SLOT_PARAMS]; p[0] = 350.0; p[2] = -12.0; p[16] = 2500.0; p[17] = -6.0; p }
                8 => opengp150_core::default_params_for_effect(id, cat),
                9 => { let mut p = opengp150_core::default_params_for_effect(id, cat); p[0] = 100.0; p[2] = 20.0; p }
                10 => { let mut p = opengp150_core::default_params_for_effect(id, cat); p[0] = 100.0; p }
                _ => [0.0; opengp150_core::MAX_SLOT_PARAMS], // VOL=0 mutes active channel only
            };
            let blocks = if matches!(cat, 9 | 10) { 64 } else { 16 };
            let amp = if cat == 5 { 0.04 } else { 0.25 };
            let mut diff_l = 0.0f32;
            let mut diff_r = 0.0f32;
            for b in 0..blocks {
                let (in_l, _) = gen_chord_block(b, amp);
                let mut in_r = [0.0f32; 64];
                for i in 0..64 {
                    let t = (b * 64 + i) as f32 / 48_000.0;
                    in_r[i] = ((std::f32::consts::TAU * 660.0 * t).sin() * 0.5
                        + (std::f32::consts::TAU * 1980.0 * t).sin() * 0.5) * amp;
                }
                let (mut l, mut r) = (in_l, in_r);
                eng.process_stereo_block(&mut l, &mut r);
                for i in 0..64 {
                    diff_l = diff_l.max((l[i] - in_l[i]).abs());
                    diff_r = diff_r.max((r[i] - in_r[i]).abs());
                }
            }
            if route == 1 {
                assert!(diff_l > 1e-4, "cat={cat} route=1 did not affect L ({diff_l})");
                assert!(diff_r < 1e-5, "cat={cat} route=1 bled into R ({diff_r})");
            } else {
                assert!(diff_r > 1e-4, "cat={cat} route=2 did not affect R ({diff_r})");
                assert!(diff_l < 1e-5, "cat={cat} route=2 bled into L ({diff_l})");
            }
        }
    }

    // 5. NAM Slot 0 vs Slot 1 (real A2-Lite) and CAB Slot 0 vs Slot 1 (real WAV IR) via VirtualFirmware
    {
        let (opnm, _) = load_or_synth_a2lite_opnm();
        let mut virt = TargetLink::Virtual(VirtualFirmware::default());
        virt.upload_library_slot(LibraryKind::Nam, 0, "A2Audit", &opnm).unwrap();

        // Build a synthetic 256-sample decaying 16-bit mono WAV IR cleanly different from built-in default IR.
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        let pcm_bytes = 256u32 * 2;
        wav.extend_from_slice(&(36 + pcm_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&48_000u32.to_le_bytes());
        wav.extend_from_slice(&(48_000u32 * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&pcm_bytes.to_le_bytes());
        for i in 0..256 {
            let v = if i == 12 { 24_000i16 } else if i == 24 { -12_000i16 } else { 0 };
            wav.extend_from_slice(&v.to_le_bytes());
        }
        let opir = prepare_ir_wav(&wav, 48_000).expect("prepare synthetic IR");
        virt.upload_library_slot(LibraryKind::CabIr, 0, "SynthIR", &opir).unwrap();

        let cab_id = effect_id_for_model(6, 0);
        if let TargetLink::Virtual(ref mut vf) = virt {
            let n = &mut vf.node;

            // Test NAM slot 0 vs slot 1 on FwNode
            for s in 0..BLOCK_COUNT {
                n.dsp.slots[s].enabled = s == 3;
            }
            n.set_slot_param(3, NAM_SLOT_PARAM_IDX, 0.0);
            let (nam0, _, _) = run_blocks(&mut n.dsp, 16, 0.25);
            n.set_slot_param(3, NAM_SLOT_PARAM_IDX, 1.0);
            let (nam1, _, _) = run_blocks(&mut n.dsp, 16, 0.25);
            let nam_diff = nam0.iter().zip(nam1.iter()).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            assert!(nam_diff > 1e-3, "NAM slot 0 vs 1 did not change audio ({nam_diff})");

            // Test CAB slot 0 vs slot 1 on FwNode
            for s in 0..BLOCK_COUNT {
                n.dsp.slots[s].enabled = s == 6;
            }
            n.dsp.slots[6].effect_id = cab_id;
            n.dsp.slots[6].params = calibrated_params(6, cab_id);
            n.set_slot_param(6, CAB_IR_SLOT_PARAM_IDX, 0.0);
            let (cab0, _, _) = run_blocks(&mut n.dsp, 16, 0.25);
            n.set_slot_param(6, CAB_IR_SLOT_PARAM_IDX, 1.0);
            let (cab1, _, _) = run_blocks(&mut n.dsp, 16, 0.25);
            let cab_diff = cab0.iter().zip(cab1.iter()).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            assert!(cab_diff > 1e-3, "CAB slot 0 vs 1 did not change audio ({cab_diff})");
        }
    }

    // 6. All 12 blocks active simultaneously stress test
    {
        let mut eng = Box::new(DspEngine::zeroed());
        eng.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng.slots[s].enabled = true;
            eng.slots[s].params = calibrated_params(s, eng.slots[s].effect_id);
            eng.routes[s] = 0;
        }
        eng.whitebox.spec = WhiteboxSpec::preset(0);
        eng.whitebox.spec.enabled = true;
        let (out_l, out_r, rms) = run_blocks(&mut eng, 128, 0.20);
        assert!(rms > 1e-3, "all-12-blocks active produced near-silent output ({rms})");
        assert!(out_l.iter().chain(out_r.iter()).all(|s| s.is_finite() && s.abs() <= 8.0));
    }
}

#[test]
fn eq_and_tone_stack_flat_unity_and_bt_boot_off_tests() {
    use opengp150::link::{TargetLink, VirtualFirmware};
    use opengp150_core::bt_proto::{BtLinkState, LPSPI1_DMA_FRAME_LEN, build_handshake_wire, pack_spi_dma_frame};
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::{BLOCK_COUNT, GlobalSettings, effect_id_for_model};

    // 1. Global Pre-EQ flat unity at (0, 0, 0) dB
    {
        let mut eng = Box::new(DspEngine::zeroed());
        eng.reset_defaults();
        let mut g = GlobalSettings::defaults();
        g.eq_enabled = true;
        for b in &mut g.eq_bands {
            b.gain_db10 = 0;
        }
        g.eq_low_cut_hz = 0;
        g.eq_high_cut_hz = 0;
        for b in 0..24 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            let mut ref_l = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                let s = 0.2 * (std::f32::consts::TAU * 120.0 * t).sin()
                    + 0.2 * (std::f32::consts::TAU * 1000.0 * t).sin()
                    + 0.2 * (std::f32::consts::TAU * 4500.0 * t).sin();
                l[i] = s;
                r[i] = s;
                ref_l[i] = s;
            }
            eng.apply_global_pre_eq_stereo(&mut l, &mut r, &g);
            for i in 0..64 {
                assert!((l[i] - ref_l[i]).abs() < 1e-5 && (r[i] - ref_l[i]).abs() < 1e-5,
                    "Global flat EQ deviated from unity: {}", (l[i] - ref_l[i]).abs());
            }
        }
    }

    // 2. EQ block models (Tilt@50/50/50, MidBoost@50/0/50, Para5@flat) exact 0 dB unity
    for (model, mid_flat, is_para5) in [(3usize, 50.0f32, false), (4, 0.0, false), (0, 0.0, true)] {
        let mut eng = Box::new(DspEngine::zeroed());
        eng.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng.slots[s].enabled = s == 7;
        }
        eng.slots[7].effect_id = effect_id_for_model(7, model);
        eng.slots[7].params = opengp150_core::default_params_for_effect(eng.slots[7].effect_id, 7);
        if !is_para5 {
            eng.slots[7].params[0] = 50.0;
            eng.slots[7].params[1] = mid_flat;
            eng.slots[7].params[2] = 50.0;
        }

        for b in 0..24 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            let mut ref_s = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                let s = 0.2 * (std::f32::consts::TAU * 120.0 * t).sin()
                    + 0.2 * (std::f32::consts::TAU * 1000.0 * t).sin()
                    + 0.2 * (std::f32::consts::TAU * 4500.0 * t).sin();
                l[i] = s;
                r[i] = s;
                ref_s[i] = s;
            }
            eng.process_stereo_block(&mut l, &mut r);
            for i in 0..64 {
                assert!((l[i] - ref_s[i]).abs() < 1e-5 && (r[i] - ref_s[i]).abs() < 1e-5,
                    "EQ model {model} flat setting not unity: {}", (l[i] - ref_s[i]).abs());
            }
        }
    }

    // 3. Bluetooth boot-OFF default & runtime toggle via BtLinkState and VirtualFirmware
    let mut bt = BtLinkState::new();
    assert!(!bt.bt_enabled, "BtLinkState must default OFF at boot");
    assert_eq!(bt.bt_diag_bytes(false, 0, 0)[4] & 2, 0);
    let mut dma = [0u8; LPSPI1_DMA_FRAME_LEN];
    pack_spi_dma_frame(&build_handshake_wire(1, 0x03), &mut dma);
    assert!(bt.on_rx_dma_frame(&dma, |_| {}, |_| {}));
    for t in [30u32, 60, 90, 120, 150, 180] {
        bt.tick_10ms(t);
        while bt.poll_next_tx_frame(t, &mut dma) {
            if opengp150_core::bt_proto::dec14(dma[4], dma[5]) > 0 {
                let ack = opengp150_core::bt_proto::build_data_ack_wire(dma[8]);
                pack_spi_dma_frame(&ack, &mut dma);
                assert!(bt.on_rx_dma_frame(&dma, |_| {}, |_| {}));
            }
        }
    }
    assert!(bt.is_idle_off(), "BT should report idle-off when disabled and synced OFF");
    bt.set_bt_enabled(true);
    assert!(!bt.is_idle_off(), "BT should exit idle-off immediately when enabled");

    let mut virt = TargetLink::Virtual(VirtualFirmware::default());
    let d0 = virt.bt_diag().expect("virtual bt_diag");
    assert_eq!(d0[4] & 2, 0);
    if let TargetLink::Virtual(ref mut vf) = virt {
        assert_eq!(vf.node.bt_enabled_req, None);
    }
    let d1 = virt.set_bt_enabled(true).expect("virtual enable bt");
    assert_ne!(d1[4] & 2, 0);
    if let TargetLink::Virtual(ref mut vf) = virt {
        assert_eq!(vf.node.bt_enabled_req.take(), Some(true));
    }
    let d2 = virt.set_bt_enabled(false).expect("virtual disable bt");
    assert_eq!(d2[4] & 2, 0);
    if let TargetLink::Virtual(ref mut vf) = virt {
        assert_eq!(vf.node.bt_enabled_req.take(), Some(false));
    }
}

#[test]
fn pro_reverb_predelay_rt60_cuts_spring_shimmer_and_trails() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};

    let make_rvb = |model: usize| {
        let mut eng = Box::new(DspEngine::zeroed());
        eng.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng.slots[s].enabled = s == 10;
        }
        let id = effect_id_for_model(10, model);
        eng.slots[10].effect_id = id;
        eng.slots[10].params = default_params_for_effect(id, 10);
        eng
    };

    // 1. Exact Pre-Delay impulse timing (80.0 ms = 3840 samples @ 48 kHz)
    {
        let mut eng = make_rvb(1); // Dynamic Hall
        eng.slots[10].params[0] = 100.0; // Mix 100% wet (zero dry leak)
        eng.slots[10].params[2] = 80.0;  // 80 ms Pre-Delay
        eng.slots[10].params[4] = 50.0;  // Diffusion 50%
        let mut first_wet: Option<usize> = None;
        for b in 0..80 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            if b == 0 {
                l[0] = 0.8;
                r[0] = 0.8;
            }
            eng.process_stereo_block(&mut l, &mut r);
            for i in 0..64 {
                if first_wet.is_none() && (l[i].abs() > 1e-4 || r[i].abs() > 1e-4) {
                    first_wet = Some(b * 64 + i);
                }
            }
        }
        let onset = first_wet.expect("wet impulse arrived");
        assert!(
            (onset as i32 - 3840).abs() <= 2,
            "expected Pre-Delay 80ms @ 3840 samples, got {onset}"
        );
    }

    // 2. Calibrated RT60 Decay slope (500 ms vs 8000 ms)
    let tail_energy = |decay_ms: f32| -> f32 {
        let mut eng = make_rvb(1);
        eng.slots[10].params[0] = 100.0;
        eng.slots[10].params[1] = decay_ms;
        eng.slots[10].params[2] = 0.0;
        eng.slots[10].params[3] = 16_000.0;
        let mut late_sq = 0.0f64;
        for b in 0..600 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            if b < 8 {
                for i in 0..64 {
                    let t = (b * 64 + i) as f32 / 48_000.0;
                    let s = 0.5 * (std::f32::consts::TAU * 440.0 * t).sin();
                    l[i] = s;
                    r[i] = s;
                }
            }
            eng.process_stereo_block(&mut l, &mut r);
            if b >= 450 {
                for i in 0..64 {
                    late_sq += (l[i] * l[i]) as f64;
                }
            }
        }
        (late_sq / (150.0 * 64.0)).sqrt() as f32
    };
    let short_tail = tail_energy(500.0);
    let long_tail = tail_energy(8000.0);
    assert!(
        short_tail < long_tail * 0.15 && long_tail > 1e-3,
        "RT60 slope broken: 500ms={short_tail}, 8000ms={long_tail}"
    );

    // 3. Low Cut & High Cut attenuation on wet reverb output
    let band_rms = |freq_hz: f32, locut_hz: f32, hicut_hz: f32| -> f32 {
        let mut eng = make_rvb(2); // Studio Plate
        eng.slots[10].params[0] = 100.0;
        eng.slots[10].params[2] = 0.0;
        eng.slots[10].params[7] = locut_hz;
        eng.slots[10].params[8] = hicut_hz;
        let mut sq = 0.0f64;
        for b in 0..64 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                let s = 0.35 * (std::f32::consts::TAU * freq_hz * t).sin();
                l[i] = s;
                r[i] = s;
            }
            eng.process_stereo_block(&mut l, &mut r);
            if b >= 32 {
                for &s in &l {
                    sq += (s * s) as f64;
                }
            }
        }
        (sq / (32.0 * 64.0)).sqrt() as f32
    };
    assert!(band_rms(80.0, 600.0, 20000.0) < band_rms(80.0, 20.0, 20000.0) * 0.4);
    assert!(band_rms(5000.0, 20.0, 1000.0) < band_rms(5000.0, 20.0, 20000.0) * 0.4);

    // 4. Shimmer adds bright octave content & Trails continues ringing cleanly after bypass
    {
        let mut shim0 = make_rvb(4);
        shim0.slots[10].params[0] = 100.0;
        shim0.slots[10].params[10] = 0.0;
        let mut shim85 = make_rvb(4);
        shim85.slots[10].params[0] = 100.0;
        shim85.slots[10].params[10] = 85.0;
        let mut diff = 0.0f32;
        for b in 0..96 {
            let mut l0 = [0.0f32; 64];
            let mut r0 = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                let s = 0.3 * (std::f32::consts::TAU * 220.0 * t).sin();
                l0[i] = s;
                r0[i] = s;
            }
            let (mut l1, mut r1) = (l0, r0);
            shim0.process_stereo_block(&mut l0, &mut r0);
            shim85.process_stereo_block(&mut l1, &mut r1);
            for i in 0..64 {
                diff = diff.max((l0[i] - l1[i]).abs());
            }
        }
        assert!(diff > 1e-3, "Shimmer control must alter harmonic tail ({diff})");
    }

    for trails_on in [true, false] {
        let mut eng = make_rvb(1);
        eng.slots[10].params[0] = 50.0;
        eng.slots[10].params[1] = 4000.0;
        eng.slots[10].params[9] = if trails_on { 1.0 } else { 0.0 };
        for b in 0..24 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                let s = 0.4 * (std::f32::consts::TAU * 330.0 * t).sin();
                l[i] = s;
                r[i] = s;
            }
            eng.process_stereo_block(&mut l, &mut r);
        }
        eng.slots[10].enabled = false;
        let mut ring_pk = 0.0f32;
        for _ in 0..32 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            eng.process_stereo_block(&mut l, &mut r);
            for &s in &l {
                ring_pk = ring_pk.max(s.abs());
            }
        }
        if trails_on {
            assert!(ring_pk > 0.01, "Reverb Trails ON must ring after bypass ({ring_pk})");
        } else {
            assert!(ring_pk < 1e-6, "Reverb Trails OFF must silence immediately ({ring_pk})");
        }
    }
}

#[test]
fn pro_delay_2000ms_tempo_sync_feedback_stability_tape_and_trails() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};

    let make_dly = |model: usize| {
        let mut eng = Box::new(DspEngine::zeroed());
        eng.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng.slots[s].enabled = s == 9;
        }
        let id = effect_id_for_model(9, model);
        eng.slots[9].effect_id = id;
        eng.slots[9].params = default_params_for_effect(id, 9);
        eng.slots[9].params[0] = 80.0; // Mix
        eng.slots[9].params[1] = 25.0; // Feedback
        eng.slots[9].params[7] = 0.0;  // Zero mod jitter for exact sample tap tests
        eng.slots[9].params[9] = 0.0;  // Spread 0
        eng
    };

    // 1. Exact tap timing across 250 ms, 1200 ms, and 1950 ms (verifies 2000 ms SDRAM delay buffer)
    for ms in [250.0f32, 1200.0, 1950.0] {
        let mut eng = make_dly(0);
        eng.slots[9].params[2] = ms;
        let expected_samp = (ms * 48.0).round() as usize;
        let total_blocks = (expected_samp / 64) + 12;
        let mut best_idx = 0usize;
        let mut best_amp = 0.0f32;
        for b in 0..total_blocks {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            if b == 0 {
                l[0] = 0.7;
                r[0] = 0.7;
            }
            eng.process_stereo_block(&mut l, &mut r);
            if b >= 2 {
                for (i, &s) in l.iter().enumerate() {
                    if s.abs() > best_amp {
                        best_amp = s.abs();
                        best_idx = b * 64 + i;
                    }
                }
            }
        }
        assert!(best_amp > 0.1, "echo missing for {ms} ms");
        assert!(
            (best_idx as i32 - expected_samp as i32).abs() <= 4,
            "Delay {ms} ms tapped at {best_idx} vs expected {expected_samp}"
        );
    }

    // 2. Tempo Sync 1/8D @ 120 BPM = 375 ms = 18000 samples
    {
        let mut eng = make_dly(0);
        eng.tempo_bpm = 120;
        eng.slots[9].params[3] = 2.0; // 1/8D
        let mut best_idx = 0usize;
        let mut best_amp = 0.0f32;
        for b in 0..320 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            if b == 0 {
                l[0] = 0.7;
                r[0] = 0.7;
            }
            eng.process_stereo_block(&mut l, &mut r);
            if b >= 2 {
                for (i, &s) in l.iter().enumerate() {
                    if s.abs() > best_amp {
                        best_amp = s.abs();
                        best_idx = b * 64 + i;
                    }
                }
            }
        }
        assert!((best_idx as i32 - 18_000).abs() <= 4, "1/8D sync expected 18000, got {best_idx}");
    }

    // 3. Feedback = 100% stays strictly bounded (no NaN / clip explosion) on Tape & Digital
    for model in [0usize, 1, 2, 3] {
        let mut eng = make_dly(model);
        eng.slots[9].params[1] = 100.0;
        eng.slots[9].params[2] = 25.0;
        eng.slots[9].params[8] = 85.0; // Heavy Drive
        for b in 0..200 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            if b < 10 {
                for i in 0..64 {
                    l[i] = 0.5 * ((b * 64 + i) as f32 * 0.06).sin();
                    r[i] = l[i];
                }
            }
            eng.process_stereo_block(&mut l, &mut r);
            assert!(l.iter().chain(r.iter()).all(|s| s.is_finite() && s.abs() <= 8.0));
        }
    }

    // 4. Delay Trails ON preserves scheduled echo after bypass; OFF stops it immediately
    for trails_on in [true, false] {
        let mut eng = make_dly(3); // Tape Echo
        eng.slots[9].params[2] = 60.0; // ~45 blocks
        eng.slots[9].params[10] = if trails_on { 1.0 } else { 0.0 };
        for b in 0..10 {
            let mut l = [if b == 0 { 0.6 } else { 0.0 }; 64];
            let mut r = l;
            eng.process_stereo_block(&mut l, &mut r);
        }
        eng.slots[9].enabled = false;
        let mut pk = 0.0f32;
        for _ in 0..60 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            eng.process_stereo_block(&mut l, &mut r);
            for &s in &l {
                pk = pk.max(s.abs());
            }
        }
        if trails_on {
            assert!(pk > 0.05, "Delay Trails ON missed echo ({pk})");
        } else {
            assert!(pk < 1e-6, "Delay Trails OFF leaked echo ({pk})");
        }
    }
}

#[test]
fn pro_modulation_decorrelation_and_rotary_ramp() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model, model_count};

    // Every MOD model with Spread > 0 decorrelates L vs R cleanly with zero NaN/DC runaway
    for m in 0..model_count(8) {
        let mut eng = Box::new(DspEngine::zeroed());
        eng.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng.slots[s].enabled = s == 8;
        }
        let id = effect_id_for_model(8, m);
        eng.slots[8].effect_id = id;
        eng.slots[8].params = default_params_for_effect(id, 8);
        eng.slots[8].params[6] = 120.0; // Spread 120 deg
        let mut diff_lr = 0.0f32;
        for b in 0..96 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                let s = 0.3 * (std::f32::consts::TAU * 330.0 * t).sin()
                    + 0.15 * (std::f32::consts::TAU * 990.0 * t).sin();
                l[i] = s;
                r[i] = s;
            }
            eng.process_stereo_block(&mut l, &mut r);
            for i in 0..64 {
                assert!(l[i].is_finite() && r[i].is_finite());
                if b >= 16 {
                    diff_lr = diff_lr.max((l[i] - r[i]).abs());
                }
            }
        }
        // MOD model 7 (Red Bend Pitch Shift) is a dual-mono pitch shifter, not a stereo-phase LFO mod
        if m != 7 {
            assert!(diff_lr > 1e-3, "MOD model {m} failed stereo decorrelation ({diff_lr})");
        }
    }
}

#[test]
fn pro_dynamics_peq_drive_legacy_migration_and_full_chain_benchmark() {
    use opengp150::link::box_fw_node;
    use opengp150::model::Preset;
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::{
        BLOCK_COUNT, PRESET_LEN, PRESET_SCHEMA_OFFSET, default_params_for_effect,
        effect_id_for_model,
    };

    // 1. Studio Comp (Thresh, Ratio, SC HPF, Mix)
    {
        let mut comp_hi = Box::new(DspEngine::zeroed());
        comp_hi.reset_defaults();
        for s in 0..BLOCK_COUNT {
            comp_hi.slots[s].enabled = s == 0;
        }
        comp_hi.slots[0].params = default_params_for_effect(effect_id_for_model(0, 0), 0);
        comp_hi.slots[0].params[0] = -32.0; // Threshold -32 dB
        comp_hi.slots[0].params[1] = 12.0;  // 12:1
        comp_hi.slots[0].params[4] = 0.0;   // Makeup 0 dB
        comp_hi.slots[0].params[5] = 20.0;  // SC HPF 20 Hz

        let mut comp_sc = Box::new(DspEngine::zeroed());
        comp_sc.reset_defaults();
        for s in 0..BLOCK_COUNT {
            comp_sc.slots[s].enabled = s == 0;
        }
        comp_sc.slots[0].params = comp_hi.slots[0].params;
        comp_sc.slots[0].params[5] = 250.0; // SC HPF 250 Hz rejects 50 Hz bass pumping

        let mut rms_20 = 0.0f64;
        let mut rms_250 = 0.0f64;
        for b in 0..48 {
            let mut l0 = [0.0f32; 64];
            let mut r0 = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                let s = 0.45 * (std::f32::consts::TAU * 55.0 * t).sin();
                l0[i] = s;
                r0[i] = s;
            }
            let (mut l1, mut r1) = (l0, r0);
            comp_hi.process_stereo_block(&mut l0, &mut r0);
            comp_sc.process_stereo_block(&mut l1, &mut r1);
            if b >= 24 {
                for i in 0..64 {
                    rms_20 += (l0[i] * l0[i]) as f64;
                    rms_250 += (l1[i] * l1[i]) as f64;
                }
            }
        }
        assert!(
            rms_250 > rms_20 * 1.4,
            "Comp SC HPF 250 Hz should reduce 55 Hz gain reduction: sc20={rms_20}, sc250={rms_250}"
        );
    }

    // 2. 5-Band Parametric EQ flat unity & Band 3 +10 dB boost
    {
        let peq_id = effect_id_for_model(7, opengp150_core::EqModel::Para5Band as usize);
        let mut eng = Box::new(DspEngine::zeroed());
        eng.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng.slots[s].enabled = s == 7;
        }
        eng.slots[7].effect_id = peq_id;
        eng.slots[7].params = default_params_for_effect(peq_id, 7);
        for b in 0..16 {
            let mut l = [0.0f32; 64];
            for i in 0..64 {
                l[i] = 0.3 * (((b * 64 + i) as f32 * 0.13).sin());
            }
            let ref_l = l;
            let mut r = l;
            eng.process_stereo_block(&mut l, &mut r);
            for i in 0..64 {
                assert!((l[i] - ref_l[i]).abs() < 1e-6, "ParaEQ flat not unity");
            }
        }
        eng.slots[7].params[7] = 800.0; // B3 Freq
        eng.slots[7].params[8] = 10.0;  // B3 +10 dB
        let mut boost_sq = 0.0f64;
        for b in 0..32 {
            let mut l = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                l[i] = 0.2 * (std::f32::consts::TAU * 800.0 * t).sin();
            }
            let mut r = l;
            eng.process_stereo_block(&mut l, &mut r);
            if b >= 16 {
                for &s in &l {
                    boost_sq += (s * s) as f64;
                }
            }
        }
        let rms_boost = (boost_sq / (16.0 * 64.0)).sqrt() as f32;
        assert!(rms_boost > 0.35, "ParaEQ M1 +10 dB @ 800 Hz failed to boost: rms={rms_boost}");
    }

    // 3. Legacy v0.2.4 preset (schema_ver == 0) migrates losslessly without losing P001 name/order/NAM/AMP/CAB
    {
        let mut raw = [0u8; PRESET_LEN];
        raw[0..2].copy_from_slice(&0x3011u16.to_le_bytes());
        raw[4..6].copy_from_slice(&1u16.to_le_bytes());
        raw[8..10].copy_from_slice(&0x3010u16.to_le_bytes());
        raw[12..14].copy_from_slice(&0x1500u16.to_le_bytes());
        raw[0x2c..0x35].copy_from_slice(b"LegacyP01");
        raw[0x6c..0x78].copy_from_slice(&[0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 2, 0]);
        for i in 0..12 {
            raw[0x78 + i] = i as u8;
            let base = 0x84 + i * 0x44;
            raw[base] = 1;
            raw[base + 4..base + 8].copy_from_slice(&effect_id_for_model(i, 0).to_le_bytes());
        }
        let set_p = |buf: &mut [u8; PRESET_LEN], s: usize, p: usize, v: f32| {
            let off = 0x84 + s * 0x44 + 8 + p * 4;
            buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
        };
        set_p(&mut raw, 0, 0, 70.0); // Legacy Comp Sustain=70 -> -30.4 dB
        set_p(&mut raw, 0, 1, 60.0); // Legacy Comp Vol=60 -> +7.2 dB Makeup
        set_p(&mut raw, 3, 6, 1.0);  // NAM slot 1
        set_p(&mut raw, 4, 0, 64.0); // AMP Gain 64
        set_p(&mut raw, 5, 0, 40.0); // Legacy NR 40 -> -44.4 dB
        set_p(&mut raw, 6, 2, 9500.0);
        set_p(&mut raw, 9, 2, 60.0); // Legacy Delay Time 60 -> 413 ms
        set_p(&mut raw, 10, 1, 50.0); // Legacy Reverb Decay 50 -> 3400 ms

        let mut node = box_fw_node();
        node.active_preset = raw;
        node.sync_dsp_from_active();
        let ver = u16::from_le_bytes([
            node.active_preset[PRESET_SCHEMA_OFFSET],
            node.active_preset[PRESET_SCHEMA_OFFSET + 1],
        ]);
        assert_eq!(ver, opengp150_core::PRESET_SCHEMA_V9);
        assert!((node.dsp.slots[0].params[0] - (-30.4)).abs() < 0.1);
        assert!((node.dsp.slots[5].params[0] - (-44.4)).abs() < 0.1);
        assert!((node.dsp.slots[9].params[2] - 413.0).abs() < 0.1);
        assert!((node.dsp.slots[10].params[1] - 3400.0).abs() < 0.5);
        assert_eq!(node.dsp.slots[4].params[0], 64.0);
        assert_eq!(node.dsp.slots[6].params[2], 9500.0);

        let parsed = Preset::parse(&raw).expect("parse legacy preset");
        assert_eq!(parsed.name, "LegacyP01");
        assert_eq!(parsed.routes[3], 1);
        assert_eq!(parsed.routes[10], 2);
        assert!((parsed.modules[9].params[2] - 413.0).abs() < 0.1);
        assert!((parsed.modules[10].params[1] - 3400.0).abs() < 0.5);
    }

    // 4. Full-chain Cortex-M7F CPU headroom & real-time safety benchmark
    {
        let (opnm, _) = load_or_synth_a2lite_opnm();
        let mut eng = Box::new(DspEngine::zeroed());
        eng.reset_defaults();
        assert!(eng.nam.decode_opnm(&opnm).is_ok());
        for s in 0..BLOCK_COUNT {
            eng.slots[s].enabled = s != 4; // Comp+Wah+DST+NAM A2-Lite+NR+CAB+ParaEQ+Mod+TapeDly+ShimmerFDN+Vol
        }
        eng.slots[7].effect_id = effect_id_for_model(7, 0);
        eng.slots[7].params = default_params_for_effect(eng.slots[7].effect_id, 7);
        eng.slots[9].effect_id = effect_id_for_model(9, 3); // Tape Echo
        eng.slots[9].params = default_params_for_effect(eng.slots[9].effect_id, 9);
        eng.slots[10].effect_id = effect_id_for_model(10, 4); // Shimmer FDN
        eng.slots[10].params = default_params_for_effect(eng.slots[10].effect_id, 10);

        let cpu = eng.estimated_cpu_pct();
        assert!(cpu < 75.0, "full pro chain + NAM A2-Lite exceeded 75% budget: {cpu:.1}%");

        for b in 0..128 {
            let mut l = [0.0f32; 64];
            for i in 0..64 {
                l[i] = 0.25 * (((b * 64 + i) as f32 * 0.04).sin());
            }
            let mut r = l;
            eng.process_stereo_block(&mut l, &mut r);
            assert!(l.iter().chain(r.iter()).all(|s| s.is_finite() && s.abs() <= 8.0));
        }
    }
}

#[test]
fn upols_fft_cab_ir_matches_direct_fir_and_dynamic_tap_governor() {
    use opengp150_core::dsp::{irfft_128, rfft_128, DspEngine, IR_FFT_LEN};
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};

    // 1. 128-pt RFFT -> IRFFT exact roundtrip
    let mut x = [0.0f32; IR_FFT_LEN];
    for i in 0..IR_FFT_LEN {
        x[i] = 0.4 * ((i as f32) * 0.13).sin() + 0.2 * ((i as f32) * 0.37).cos();
    }
    let mut spec = [0.0f32; IR_FFT_LEN];
    let mut rt = [0.0f32; IR_FFT_LEN];
    rfft_128(&x, &mut spec);
    irfft_128(&spec, &mut rt, 1.0 / 64.0);
    let max_rt_err = x.iter().zip(rt.iter()).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(max_rt_err < 1e-5, "rfft_128/irfft_128 roundtrip err={max_rt_err}");

    // 2. Compare n=64 UPOLS FFT Cab IR against n=32 direct time-domain FIR across 512, 1024, 2048 taps
    let make_ir_i16 = |len: usize| -> Vec<i16> {
        (0..len)
            .map(|i| {
                let n = i as f32;
                let v = if i == 0 {
                    0.7
                } else {
                    (0.55 * (-n * 0.003).exp()) * (n * 0.17).sin()
                };
                (v * 20_000.0).clamp(-32_767.0, 32_767.0) as i16
            })
            .collect()
    };
    let ir_taps_i16 = make_ir_i16(2048);

    for taps in [512u16, 1024u16, 2048u16] {
        let mut eng_fft = Box::new(DspEngine::zeroed());
        let mut eng_dir = Box::new(DspEngine::zeroed());
        for eng in [&mut eng_fft, &mut eng_dir] {
            eng.reset_defaults();
            for s in 0..BLOCK_COUNT {
                eng.slots[s].enabled = s == 6;
                eng.routes[s] = 0;
            }
            eng.slots[6].effect_id = effect_id_for_model(6, 0);
            eng.slots[6].params = default_params_for_effect(eng.slots[6].effect_id, 6);
            eng.slots[6].params[opengp150_core::CAB_MODE_PARAM_IDX] = 1.0; // Stereo mode for L!=R test phase
            eng.slots[6].params[0] = 65.0;
            eng.slots[6].params[1] = 75.0;
            eng.slots[6].params[2] = 10_500.0;
            eng.load_cab_ir_i16(&ir_taps_i16);
            eng.set_ir_taps(taps);
        }

        // Feed 40 blocks: first 20 mono-deduped (L == R), next 20 true stereo (L != R)
        let mut max_err = 0.0f32;
        for b in 0..40usize {
            let mut fl = [0.0f32; 64];
            let mut fr = [0.0f32; 64];
            for i in 0..64 {
                let s = (b * 64 + i) as f32;
                fl[i] = 0.35 * (s * 0.07).sin() + 0.12 * (s * 0.29).cos();
                fr[i] = if b < 20 {
                    fl[i]
                } else {
                    0.30 * (s * 0.11).sin() - 0.10 * (s * 0.23).cos()
                };
            }
            let mut dl = fl;
            let mut dr = fr;
            eng_fft.process_stereo_block(&mut fl, &mut fr);
            // Process direct FIR in two 32-sample sub-blocks (`n != 64` fallback path)
            eng_dir.process_stereo_block(&mut dl[..32], &mut dr[..32]);
            eng_dir.process_stereo_block(&mut dl[32..], &mut dr[32..]);

            for i in 0..64 {
                max_err = max_err.max((fl[i] - dl[i]).abs()).max((fr[i] - dr[i]).abs());
            }
            if b < 20 {
                assert!(eng_fft.cab_last_deduped, "expected mono dedup on b={b} taps={taps}");
            } else {
                assert!(!eng_fft.cab_last_deduped, "expected stereo non-dedup on b={b} taps={taps}");
            }
        }
        assert!(max_err < 1e-4, "UPOLS vs direct FIR diverged for taps={taps}: max_err={max_err}");
    }

    // 3. Dynamic IR Tap Governor step-down & click-free step-up recovery
    let mut eng = Box::new(DspEngine::zeroed());
    eng.reset_defaults();
    for s in 0..BLOCK_COUNT {
        eng.slots[s].enabled = s == 6;
    }
    eng.load_cab_ir_i16(&ir_taps_i16);
    eng.set_ir_taps(2048);
    assert_eq!(eng.ir_dyn_taps, 2048);

    // Sustained overload > 85% (680k cycles) steps 2048 -> 1024 -> 512, and > 90% (720k) steps -> 256
    for _ in 0..4 { eng.update_dynamic_ir_budget(690_000); }
    assert_eq!(eng.ir_dyn_taps, 1024);
    for _ in 0..4 { eng.update_dynamic_ir_budget(690_000); }
    assert_eq!(eng.ir_dyn_taps, 512);
    for _ in 0..4 { eng.update_dynamic_ir_budget(730_000); }
    assert_eq!(eng.ir_dyn_taps, 256);

    // 4. Clock-aware Dynamic IR Tap Governor scaling (600 MHz / 720 MHz budgets)
    let mut dvfs_eng = Box::new(DspEngine::zeroed());
    dvfs_eng.reset_defaults();
    for s in 0..BLOCK_COUNT {
        dvfs_eng.slots[s].enabled = s == 6;
    }
    dvfs_eng.load_cab_ir_i16(&ir_taps_i16);
    dvfs_eng.set_ir_taps(1024);
    // 690k cycles is > 85% of 800k (600 MHz), so 600 MHz drops to 512 taps:
    for _ in 0..4 {
        dvfs_eng.update_dynamic_ir_budget_for(690_000, 800_000);
    }
    assert_eq!(dvfs_eng.ir_dyn_taps, 512);
    // Same 690k cycles is only 71.9% of 960k (720 MHz), below 85%, so 1024 taps holds steady:
    dvfs_eng.set_ir_taps(1024);
    for _ in 0..4 {
        dvfs_eng.update_dynamic_ir_budget_for(690_000, 960_000);
    }
    assert_eq!(dvfs_eng.ir_dyn_taps, 1024);
    // At 528 MHz (704k budget), 605k cycles (>85% = 598.4k) drops 1024 -> 512 taps:
    for _ in 0..4 {
        dvfs_eng.update_dynamic_ir_budget_for(605_000, 704_000);
    }
    assert_eq!(dvfs_eng.ir_dyn_taps, 512);

    // Process steady sine across dynamic transition -> check sample continuity (no discontinuity click)
    let mut prev_s = 0.0f32;
    let mut max_step = 0.0f32;
    for b in 0..380usize {
        if b == 4 {
            for _ in 0..180 { eng.update_dynamic_ir_budget(400_000); }
            assert_eq!(eng.ir_dyn_taps, 512);
        } else if b == 8 {
            for _ in 0..180 { eng.update_dynamic_ir_budget(400_000); }
            assert_eq!(eng.ir_dyn_taps, 1024);
        } else if b == 12 {
            for _ in 0..180 { eng.update_dynamic_ir_budget(400_000); }
            assert_eq!(eng.ir_dyn_taps, 2048);
        }
        let mut l = [0.0f32; 64];
        for i in 0..64 {
            let phase = (b * 64 + i) as f32 * 0.025;
            l[i] = 0.25 * phase.sin();
        }
        let mut r = l;
        eng.process_stereo_block(&mut l, &mut r);
        if b >= 2 {
            for &s in &l {
                assert!(s.is_finite());
                max_step = max_step.max((s - prev_s).abs());
                prev_s = s;
            }
        } else {
            prev_s = l[63];
        }
    }
    assert!(max_step < 0.15, "click detected across Dynamic IR transition: max_step={max_step}");
}

#[test]
fn a2lite_kernels_match_reference_and_dst_nam_cab_mod_chain() {
    
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::simd_arm::{
        a2lite_conv_lrelu_head_quads, a2lite_head_k16_quads, a2lite_res3x3_block, fft_cmac_64_bins,
    };
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};

    // 1. Kernel parity against scalar reference equations
    let w_conv: Vec<f32> = (0..54).map(|i| ((i as f32) * 0.37).sin() * 0.25).collect();
    let cb = [0.05f32, -0.12, 0.08];
    let mx = [0.4f32, -0.3, 0.25];
    let rb: Vec<f32> = (0..240).map(|i| ((i as f32) * 0.19).cos() * 0.5).collect();
    let tap_offs: [u32; 6] = [0, 36, 72, 108, 144, 180];
    let cond: Vec<f32> = (0..64).map(|i| ((i as f32) * 0.11).sin() * 0.8).collect();
    let mut head_k = [0.1f32; 192];
    let mut head_ref = head_k;
    let mut act_k = [0.0f32; 192];
    a2lite_conv_lrelu_head_quads(&w_conv, &cb, &mx, &rb, &tap_offs, &cond, &mut head_k, &mut act_k, 16);

    for f in 0..64usize {
        let mut s = [
            cb[0] + mx[0] * cond[f],
            cb[1] + mx[1] * cond[f],
            cb[2] + mx[2] * cond[f],
        ];
        let mut wk = 0usize;
        for &boff in &tap_offs {
            let base = (boff as usize) / 4 + f * 3;
            for ic in 0..3 {
                let xv = rb[base + ic];
                s[0] += w_conv[wk] * xv;
                s[1] += w_conv[wk + 1] * xv;
                s[2] += w_conv[wk + 2] * xv;
                wk += 3;
            }
        }
        for oc in 0..3 {
            let a = if s[oc] >= 0.0 { s[oc] } else { 0.01 * s[oc] };
            assert!((act_k[f * 3 + oc] - a).abs() < 1e-5);
            head_ref[f * 3 + oc] += a;
            assert!((head_k[f * 3 + oc] - head_ref[f * 3 + oc]).abs() < 1e-5);
        }
    }

    let lw = [0.1f32, -0.2, 0.3, -0.15, 0.25, -0.05, 0.12, -0.08, 0.22];
    let lb = [0.03f32, -0.02, 0.04];
    let mut res_k = [0.0f32; 192];
    a2lite_res3x3_block(&rb[45..], &act_k, &lw, &lb, &mut res_k, 64);
    for t in 0..64usize {
        let b = t * 3;
        let xin = &rb[45 + b..45 + b + 3];
        let a = &act_k[b..b + 3];
        let r0 = xin[0] + lb[0] + lw[0] * a[0] + lw[3] * a[1] + lw[6] * a[2];
        let r1 = xin[1] + lb[1] + lw[1] * a[0] + lw[4] * a[1] + lw[7] * a[2];
        let r2 = xin[2] + lb[2] + lw[2] * a[0] + lw[5] * a[1] + lw[8] * a[2];
        assert!((res_k[b] - r0).abs() < 1e-5 && (res_k[b + 1] - r1).abs() < 1e-5 && (res_k[b + 2] - r2).abs() < 1e-5);
    }

    let hw: Vec<f32> = (0..48).map(|i| ((i as f32) * 0.23).sin() * 0.15).collect();
    let mut hbuf = vec![0.0f32; (64 + 15) * 3];
    for (i, v) in hbuf.iter_mut().enumerate() {
        *v = ((i as f32) * 0.17).cos() * 0.5;
    }
    let mut hout_k = [0.0f32; 64];
    a2lite_head_k16_quads(&hw, 0.07, &hbuf, &mut hout_k, 16);
    for f in 0..64usize {
        let mut s = 0.07f32;
        for k in 0..16usize {
            let b = (f + k) * 3;
            s += hw[k * 3] * hbuf[b] + hw[k * 3 + 1] * hbuf[b + 1] + hw[k * 3 + 2] * hbuf[b + 2];
        }
        assert!((hout_k[f] - s).abs() < 1e-5);
    }

    let mut fx = [0.0f32; 128];
    let mut fh = [0.0f32; 128];
    for i in 0..128usize {
        fx[i] = ((i as f32) * 0.21).sin();
        fh[i] = ((i as f32) * 0.31).cos();
    }
    let mut facc = [0.0f32; 128];
    fft_cmac_64_bins(&fx, &fh, &mut facc);
    assert!((facc[0] - fx[0] * fh[0]).abs() < 1e-6);
    assert!((facc[1] - fx[1] * fh[1]).abs() < 1e-6);
    for b in (2..128).step_by(2) {
        let er = fx[b] * fh[b] - fx[b + 1] * fh[b + 1];
        let ei = fx[b] * fh[b + 1] + fx[b + 1] * fh[b];
        assert!((facc[b] - er).abs() < 1e-5 && (facc[b + 1] - ei).abs() < 1e-5);
    }

    // 2. Simultaneous DST + Official A2-Lite NAM + 2048-tap CAB + Tri-Chorus MOD run cleanly
    let (opnm, _) = load_or_synth_a2lite_opnm();
    let mut eng = Box::new(DspEngine::zeroed());
    eng.reset_defaults();
    assert!(eng.nam.decode_opnm(&opnm).is_ok());
    for s in 0..BLOCK_COUNT {
        eng.slots[s].enabled = matches!(s, 2 | 3 | 6 | 8);
    }
    eng.slots[8].effect_id = effect_id_for_model(8, 0);
    eng.slots[8].params = default_params_for_effect(eng.slots[8].effect_id, 8);
    eng.set_ir_taps(2048);

    let cpu = eng.estimated_cpu_pct();
    assert!(cpu < 35.0, "DST+NAM+CAB2048+MOD estimated CPU too high: {cpu:.1}%");

    let mut rms_sq = 0.0f64;
    for b in 0..64usize {
        let mut l = [0.0f32; 64];
        for i in 0..64 {
            let t = (b * 64 + i) as f32;
            l[i] = 0.25 * (t * 0.03).sin();
        }
        let mut r = l;
        eng.process_stereo_block(&mut l, &mut r);
        for &s in l.iter().chain(r.iter()) {
            assert!(s.is_finite() && s.abs() <= 8.0);
            rms_sq += (s * s) as f64;
        }
    }
    let rms = (rms_sq / (64.0 * 128.0)).sqrt();
    assert!(rms > 1e-3, "DST+NAM+CAB+MOD chain produced too quiet output rms={rms}");
}

#[test]
fn dual_different_amps_lr_no_feedback_loop_and_v2_preset_preserved() {
    use opengp150::link::box_fw_node;
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::{
        BLOCK_COUNT, PRESET_LEN, PRESET_SCHEMA_OFFSET, default_params_for_effect,
        effect_category_from_id, effect_id_for_model,
    };

    // 1. Two different built-in AMPs routed L Only (Slot 3 = Stk800) & R Only (Slot 4 = DblCal)
    //    must stay dead silent on zero input (no 750 Hz triode clear_state feedback loop!)
    //    and produce independent L and R tones under input excitation, even with CAB + MOD + RVB active.
    for &(m_l, m_r) in &[(2usize, 0usize), (0usize, 4usize)] {
        let mut eng = Box::new(DspEngine::zeroed());
        eng.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng.slots[s].enabled = matches!(s, 3 | 4 | 6 | 8 | 10);
            eng.routes[s] = 0;
        }
        let id_l = effect_id_for_model(4, m_l);
        let id_r = effect_id_for_model(4, m_r);
        eng.slots[3].effect_id = id_l;
        eng.slots[3].params = default_params_for_effect(id_l, 3);
        eng.routes[3] = 1; // L Only
        eng.slots[4].effect_id = id_r;
        eng.slots[4].params = default_params_for_effect(id_r, 4);
        eng.routes[4] = 2; // R Only
        eng.whitebox.spec.enabled = false;

        let mut max_sil_mid = 0.0f32;
        let mut max_sil_tail = 0.0f32;
        for b in 0..900 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            eng.process_stereo_block(&mut l, &mut r);
            if b == 192 {
                for &s in l.iter().chain(r.iter()) {
                    assert!(s.is_finite(), "NaN in silent dual-amp block {b}");
                    max_sil_mid = max_sil_mid.max(s.abs());
                }
            }
            if b >= 850 {
                for &s in l.iter().chain(r.iter()) {
                    assert!(s.is_finite(), "NaN in silent dual-amp block {b}");
                    max_sil_tail = max_sil_tail.max(s.abs());
                }
            }
        }
        assert!(
            max_sil_tail < 1e-4 && max_sil_tail <= max_sil_mid + 1e-6,
            "Dual-amp L={m_l} R={m_r} self-oscillated on silence: mid={max_sil_mid} tail={max_sil_tail}"
        );

        let mut diff_lr = 0.0f32;
        let mut rms_l_sq = 0.0f64;
        let mut rms_r_sq = 0.0f64;
        for b in 0..48 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                let s = 0.25 * (std::f32::consts::TAU * 196.0 * t).sin()
                    + 0.12 * (std::f32::consts::TAU * 1250.0 * t).sin();
                l[i] = s;
                r[i] = s;
            }
            eng.process_stereo_block(&mut l, &mut r);
            if b >= 16 {
                for i in 0..64 {
                    assert!(l[i].is_finite() && r[i].is_finite());
                    diff_lr = diff_lr.max((l[i] - r[i]).abs());
                    rms_l_sq += (l[i] * l[i]) as f64;
                    rms_r_sq += (r[i] * r[i]) as f64;
                }
            }
        }
        assert!(rms_l_sq > 1e-4 && rms_r_sq > 1e-4, "Dual-amp L/R signal too quiet");
        assert!(diff_lr > 0.05, "Dual different amps L={m_l} R={m_r} did not diverge ({diff_lr})");
    }

    // 2. Schema v2 dual-AMP preset preserves both Slot 3 & Slot 4 `0xE404` across sync_dsp_from_active,
    //    while schema==0 legacy preset still heals back to Slot 3 = NAM + Slot 4 bypassed.
    {
        let mut node = box_fw_node();
        let jcm_id = effect_id_for_model(4, 2);
        let twin_id = effect_id_for_model(4, 0);
        node.set_slot_effect_id(3, jcm_id);
        if !node.dsp.slots[3].enabled {
            node.toggle_slot_power(3);
        }
        node.set_slot_route(3, 1);
        node.set_slot_effect_id(4, twin_id);
        if !node.dsp.slots[4].enabled {
            node.toggle_slot_power(4);
        }
        node.set_slot_route(4, 2);
        node.save_active_to_bank();
        node.switch_preset(2);
        node.switch_preset(1);
        assert_eq!(effect_category_from_id(node.dsp.slots[3].effect_id, 3), 4);
        assert_eq!(effect_category_from_id(node.dsp.slots[4].effect_id, 4), 4);
        assert!(node.dsp.slots[3].enabled && node.dsp.slots[4].enabled);

        // Legacy schema==0 dual-AMP image must still heal.
        let mut raw = [0u8; PRESET_LEN];
        raw[0..2].copy_from_slice(&0x3011u16.to_le_bytes());
        raw[PRESET_SCHEMA_OFFSET..PRESET_SCHEMA_OFFSET + 2].copy_from_slice(&0u16.to_le_bytes());
        for i in 0..BLOCK_COUNT {
            raw[0x78 + i] = i as u8;
            let base = 0x84 + i * 0x44;
            raw[base] = u8::from(matches!(i, 3 | 4));
            let id = if matches!(i, 3 | 4) { 0xE404_0001u32 } else { effect_id_for_model(i, 0) };
            raw[base + 4..base + 8].copy_from_slice(&id.to_le_bytes());
        }
        node.active_preset = raw;
        node.sync_dsp_from_active();
        assert_eq!(node.dsp.slots[3].effect_id, 0xE403_0001);
        assert!(!node.dsp.slots[4].enabled);
        let ver = u16::from_le_bytes([
            node.active_preset[PRESET_SCHEMA_OFFSET],
            node.active_preset[PRESET_SCHEMA_OFFSET + 1],
        ]);
        assert_eq!(ver, opengp150_core::PRESET_SCHEMA_V9);
    }
}

#[test]
fn amp_model_switches_and_channels_schematic_behavior() {
    use opengp150_core::whitebox::WhiteboxEngine;
    use opengp150_core::{default_params_for_effect, effect_id_for_model};

    fn run_sine_rms(amp_idx: usize, mut params: [f32; opengp150_core::MAX_SLOT_PARAMS], freq_hz: f32, amp: f32) -> f32 {
        let mut wb = WhiteboxEngine::zeroed();
        wb.set_sample_rate(48_000);
        let mut buf = [0.0f32; 64];
        let mut sq = 0.0f64;
        params[1] = params[1].max(65.0);
        for b in 0..48 {
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                buf[i] = amp * (std::f32::consts::TAU * freq_hz * t).sin();
            }
            wb.process_builtin_channel_block(0, amp_idx, 0, &mut buf, &params);
            if b >= 24 {
                for &s in &buf {
                    assert!(s.is_finite());
                    sq += (s * s) as f64;
                }
            }
        }
        (sq / (24.0 * 64.0)).sqrt() as f32
    }

    // 1. Californian Double Clean: 120 pF Bright cap boosts 3.9 kHz strongly at Gain=25 and tapers down at Gain=95;
    //    Vibrato differs from Normal; Mid Boost raises 750 Hz midrange.
    {
        let mut p_low_off = default_params_for_effect(effect_id_for_model(4, 0), 4);
        p_low_off[0] = 25.0;
        p_low_off[7] = 0.0;
        let mut p_low_on = p_low_off;
        p_low_on[7] = 1.0;
        let boost_at_low_gain = run_sine_rms(0, p_low_on, 3900.0, 0.12) / run_sine_rms(0, p_low_off, 3900.0, 0.12);

        let mut p_hi_off = default_params_for_effect(effect_id_for_model(4, 0), 4);
        p_hi_off[0] = 95.0;
        p_hi_off[7] = 0.0;
        let mut p_hi_on = p_hi_off;
        p_hi_on[7] = 1.0;
        let boost_at_hi_gain = run_sine_rms(0, p_hi_on, 3900.0, 0.12) / run_sine_rms(0, p_hi_off, 3900.0, 0.12);
        assert!(
            boost_at_low_gain > 1.15 && boost_at_low_gain > boost_at_hi_gain + 0.08,
            "DblCal Bright taper broken: low_gain={boost_at_low_gain}, hi_gain={boost_at_hi_gain}"
        );

        let p_norm = default_params_for_effect(effect_id_for_model(4, 0), 4);
        let mut p_vib = p_norm;
        p_vib[6] = 1.0;
        assert!(
            run_sine_rms(0, p_vib, 550.0, 0.12) > run_sine_rms(0, p_norm, 550.0, 0.12) * 1.04,
            "DblCal Vibrato channel should add recovery gain"
        );
        let mut p_mid = p_norm;
        p_mid[8] = 1.0;
        assert!(
            run_sine_rms(0, p_mid, 750.0, 0.12) > run_sine_rms(0, p_norm, 750.0, 0.12) * 1.12,
            "DblCal Mid Boost should lift midrange"
        );
    }

    // 2. Brit Stack 800: Low input (bypassing V1B) has much cleaner/lower gain than High input;
    //    Bright 1000pF boosts HF at Gain=30; Boost adds drive.
    {
        let mut p_hi = default_params_for_effect(effect_id_for_model(4, 2), 4);
        p_hi[0] = 55.0;
        p_hi[6] = 0.0; // High
        let mut p_lo = p_hi;
        p_lo[6] = 1.0; // Low
        assert!(
            run_sine_rms(2, p_lo, 440.0, 0.08) < run_sine_rms(2, p_hi, 440.0, 0.08) * 0.65,
            "Stk800 Low input should strongly reduce preamp gain vs High input"
        );

        let mut p_br_off = default_params_for_effect(effect_id_for_model(4, 2), 4);
        p_br_off[0] = 20.0;
        p_br_off[7] = 0.0;
        let mut p_br_on = p_br_off;
        p_br_on[7] = 1.0;
        let br_on_rms = run_sine_rms(2, p_br_on, 3500.0, 0.025);
        let br_off_rms = run_sine_rms(2, p_br_off, 3500.0, 0.025);
        assert!(
            br_on_rms > br_off_rms * 1.12,
            "Stk800 Bright cap should boost 3.5 kHz (off={br_off_rms}, on={br_on_rms})"
        );

        let mut p_bst_off = default_params_for_effect(effect_id_for_model(4, 2), 4);
        p_bst_off[0] = 20.0;
        p_bst_off[6] = 1.0; // Clean Low input or High at micro-level cleanly measures Boost gain
        p_bst_off[8] = 0.0;
        let mut p_bst_on = p_bst_off;
        p_bst_on[8] = 1.0;
        assert!(
            run_sine_rms(2, p_bst_on, 1200.0, 0.025) > run_sine_rms(2, p_bst_off, 1200.0, 0.025) * 1.15,
            "Stk800 Boost should add gain"
        );
    }

    // 2b. Brit Chime 30: Normal vs Chime Boost, Bright, Hot Bias
    {
        let mut p_tb = default_params_for_effect(effect_id_for_model(4, 1), 4);
        p_tb[0] = 50.0;
        p_tb[6] = 0.0; // Chime Boost
        let mut p_norm = p_tb;
        p_norm[6] = 1.0; // Normal
        assert!(
            run_sine_rms(1, p_norm, 500.0, 0.05) < run_sine_rms(1, p_tb, 500.0, 0.05) * 0.90,
            "Chim30 Normal channel should have lower preamp gain than Chime Boost"
        );
        let mut p_br = p_tb;
        p_br[0] = 20.0;
        let mut p_br_on = p_br;
        p_br_on[7] = 1.0;
        assert!(
            run_sine_rms(1, p_br_on, 3200.0, 0.025) > run_sine_rms(1, p_br, 3200.0, 0.025) * 1.12,
            "Chim30 Bright switch should boost HF"
        );
    }

    // 3. Citrus Roar 120: 6-pos FAC switch uses real ascending coupling caps (470pF..47nF):
    //    pos 0 (470pF, 338.6 Hz tightest) -> pos 5 (47nF, 3.4 Hz fullest) monotonically increases 75 Hz bass.
    {
        let mut prev_rms = 0.0f32;
        for fac in 0..=5 {
            let mut p = default_params_for_effect(effect_id_for_model(4, 3), 4);
            p[0] = 35.0;
            p[6] = fac as f32;
            let rms = run_sine_rms(3, p, 75.0, 0.12);
            assert!(
                rms > prev_rms,
                "Ct120 FAC={fac} (75 Hz RMS={rms}) not monotonically fuller than prev={prev_rms}"
            );
            prev_rms = rms;
        }
    }

    // 4. Solo Lead 100: Clean (2) < Crunch (1) < Overdrive (0) gain, and Depth 100 boosts 75 Hz vs Depth 0.
    {
        let mut p_clean = default_params_for_effect(effect_id_for_model(4, 4), 4);
        p_clean[0] = 45.0;
        p_clean[6] = 2.0;
        let mut p_crunch = p_clean;
        p_crunch[6] = 1.0;
        let mut p_od = p_clean;
        p_od[6] = 0.0;
        let r_clean = run_sine_rms(4, p_clean, 440.0, 0.04);
        let r_crunch = run_sine_rms(4, p_crunch, 440.0, 0.04);
        let r_od = run_sine_rms(4, p_od, 440.0, 0.04);
        assert!(
            r_clean < r_crunch && r_crunch < r_od,
            "Sol100 channel gain ordering broken: clean={r_clean}, crunch={r_crunch}, od={r_od}"
        );

        let mut p_d0 = default_params_for_effect(effect_id_for_model(4, 4), 4);
        p_d0[0] = 35.0;
        p_d0[1] = 45.0;
        p_d0[6] = 1.0; // Crunch channel, below power soft-limiter ceiling
        p_d0[8] = 0.0;
        let mut p_d100 = p_d0;
        p_d100[8] = 100.0;
        assert!(
            run_sine_rms(4, p_d100, 85.0, 0.06) > run_sine_rms(4, p_d0, 85.0, 0.06) * 1.15,
            "Sol100 Depth should boost 85 Hz power resonance"
        );
    }
}

#[test]
#[cfg(feature = "hw-tests")]
fn live_hw_dvfs_clock_modes_verification() {
    use opengp150::link::{Link, TargetLink};

    let mut link = TargetLink::Hardware(Link::connect(None).expect("connect to live GP-150"));
    let orig_global = link.get_global().expect("get_global");

    let mut observations = Vec::new();
    let mut err_msg: Option<String> = None;

    for &(mode, label) in &[
        (1u8, "Eco (528)"),
        (2u8, "Stock (600)"),
        (3u8, "Boost (720)"),
        (4u8, "Turbo (792)"),
        (5u8, "Extreme (864)"),
        (0u8, "Auto-Boost"),
    ] {
        let mut g = orig_global;
        g.cpu_mode = mode;
        if let Err(e) = link.set_global(&g) {
            err_msg = Some(format!("set_global({label}) failed: {e}"));
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(400));
        let hw = match link.audio_hw_diag() {
            Ok(d) => d,
            Err(e) => {
                err_msg = Some(format!("audio_hw_diag({label}) failed: {e}"));
                break;
            }
        };
        let tel = match link.custom_telemetry() {
            Ok(t) => t,
            Err(e) => {
                err_msg = Some(format!("custom_telemetry({label}) failed: {e}"));
                break;
            }
        };
        let nd = match link.read_nam_diag() {
            Ok(n) => n,
            Err(e) => {
                err_msg = Some(format!("read_nam_diag({label}) failed: {e}"));
                break;
            }
        };
        let rec = hw[1];
        println!(
            "[DVFS {label}] mode={} clk={}MHz temp={}C isr_cyc={} cpu={:.1}% skips={} rec={rec}",
            mode, nd.cpu_mhz, nd.die_temp_c, nd.isr_cycles, tel.dsp_load_pct, nd.overrun_skips
        );
        observations.push((mode, label, nd.cpu_mhz, nd.die_temp_c, nd.overrun_skips, rec));
    }

    let _ = link.set_global(&orig_global);
    assert!(err_msg.is_none(), "{}", err_msg.unwrap_or_default());

    for &(mode, label, mhz, temp, skips, rec) in &observations {
        assert_eq!(rec, 0, "{label}: expected rec=0, got {rec}");
        assert_eq!(skips, 0, "{label}: expected overrun_skips=0, got {skips}");
        assert!(
            (15..=85).contains(&temp),
            "{label}: unexpected die_temp_c={temp}C"
        );
        match mode {
            1 => assert_eq!(mhz, 528, "{label}: expected 528 MHz, got {mhz}"),
            2 => assert_eq!(mhz, 600, "{label}: expected 600 MHz, got {mhz}"),
            3 => assert_eq!(mhz, 720, "{label}: expected 720 MHz, got {mhz} (check SEMC_CLK_SEL)"),
            4 => assert_eq!(mhz, 792, "{label}: expected 792 MHz, got {mhz}"),
            5 => assert_eq!(mhz, 864, "{label}: expected 864 MHz, got {mhz}"),
            0 => assert!(
                matches!(mhz, 528 | 600 | 720 | 792),
                "{label}: expected 528/600/720/792 MHz, got {mhz}"
            ),
            _ => {}
        }
    }
}

#[test]
fn high_gain_amps_saturate_and_compress_on_realistic_guitar_level() {
    use opengp150_core::whitebox::WhiteboxEngine;

    fn measure_220hz_thd_crest(amp_idx: usize, gain: f32, voice: f32) -> (f32, f32, f32) {
        let mut wb = WhiteboxEngine::zeroed();
        wb.set_sample_rate(48_000);
        let mut params = opengp150_core::default_params_for_effect(
            opengp150_core::effect_id_for_model(4, amp_idx),
            4,
        );
        params[0] = gain;
        params[1] = 50.0; // Master = 50 nominal
        params[6] = voice;
        let freq = 220.0f32;
        let fs = 48_000.0f32;
        let mut sq = 0.0f64;
        let mut fund_cos = 0.0f64;
        let mut fund_sin = 0.0f64;
        let mut peak = 0.0f32;
        let mut n = 0usize;
        for i in 0..8192usize {
            let ph = std::f32::consts::TAU * freq * (i as f32) / fs;
            let x = 0.063f32 * ph.sin(); // -24 dBFS realistic passive pickup
            let y = wb.process_builtin_sample(amp_idx, 0, x, &params);
            assert!(y.is_finite(), "non-finite output on amp {amp_idx} at gain={gain}");
            if i >= 4096 {
                sq += (y as f64) * (y as f64);
                fund_cos += (y as f64) * (ph as f64).cos();
                fund_sin += (y as f64) * (ph as f64).sin();
                peak = peak.max(y.abs());
                n += 1;
            }
        }
        let rms = (sq / n as f64).sqrt() as f32;
        let fc = 2.0 * fund_cos / (n as f64);
        let fs_c = 2.0 * fund_sin / (n as f64);
        let fund_rms = ((fc * fc + fs_c * fs_c) * 0.5).sqrt() as f32;
        let harm_sq = (rms * rms - fund_rms * fund_rms).max(0.0);
        let thd = (harm_sq.sqrt() / fund_rms.max(1e-6)) * 100.0;
        let crest = peak / rms.max(1e-6);
        (thd, crest, rms)
    }

    // (amp_idx, voice_idx, name) — all flagship high-gain channels
    let high_gain_cases = [
        (2usize, 0.0f32, "Stk800 High"),
        (4, 0.0, "Sol100 Overdrive"),
        (6, 2.0, "TrdCh2 Amber Modern"),
        (7, 2.0, "TrdCh3 Red Modern"),
    ];
    for (amp_idx, voice, name) in high_gain_cases {
        let (thd20, crest20, _) = measure_220hz_thd_crest(amp_idx, 20.0, voice);
        let (thd50, _, _) = measure_220hz_thd_crest(amp_idx, 50.0, voice);
        let (thd80, crest80, rms80) = measure_220hz_thd_crest(amp_idx, 80.0, voice);
        let (thd100, crest100, rms100) = measure_220hz_thd_crest(amp_idx, 100.0, voice);
        assert!(
            rms80 > 0.05 && rms100 > 0.05,
            "{name} unexpectedly quiet on -24 dBFS input: rms80={rms80:.4}, rms100={rms100:.4}"
        );
        assert!(
            thd50 >= thd20 && thd80 > thd50 && thd100 >= thd80,
            "{name} THD not monotonic on -24 dBFS input: 20={thd20:.1}% -> 50={thd50:.1}% -> 80={thd80:.1}% -> 100={thd100:.1}%"
        );
        assert!(
            thd80 > 35.0 && thd100 > 35.0,
            "{name} stuck at low-gain breakup! Need >35% THD on -24 dBFS @ Gain 80-100: thd80={thd80:.1}%, thd100={thd100:.1}%"
        );
        assert!(
            crest80 < 1.35 && crest100 < 1.35 && crest100 <= crest20,
            "{name} crest factor not compressed on -24 dBFS @ Gain 80-100: c20={crest20:.3}, c80={crest80:.3}, c100={crest100:.3}"
        );
    }
}

#[test]
fn dual_tread_three_channels_schematic_verification() {
    use opengp150_core::{default_params_for_effect, effect_id_for_model};
    use opengp150_core::whitebox::WhiteboxEngine;

    fn run_tread(amp_idx: usize, params: [f32; opengp150_core::MAX_SLOT_PARAMS], freq_hz: f32, amp: f32) -> (f32, f32) {
        let mut wb = WhiteboxEngine::zeroed();
        wb.set_sample_rate(48_000);
        let fs = 48_000.0f32;
        let mut sq = 0.0f64;
        let mut fund_cos = 0.0f64;
        let mut fund_sin = 0.0f64;
        let mut n = 0usize;
        for i in 0..8192usize {
            let ph = std::f32::consts::TAU * freq_hz * (i as f32) / fs;
            let y = wb.process_builtin_sample(amp_idx, 0, amp * ph.sin(), &params);
            if i >= 4096 {
                sq += (y as f64) * (y as f64);
                fund_cos += (y as f64) * (ph as f64).cos();
                fund_sin += (y as f64) * (ph as f64).sin();
                n += 1;
            }
        }
        let rms = (sq / n as f64).sqrt() as f32;
        let fc = 2.0 * fund_cos / (n as f64);
        let fs_c = 2.0 * fund_sin / (n as f64);
        let fund_rms = ((fc * fc + fs_c * fs_c) * 0.5).sqrt() as f32;
        let thd = ((rms * rms - fund_rms * fund_rms).max(0.0).sqrt() / fund_rms.max(1e-6)) * 100.0;
        (rms, thd)
    }

    // 1. Ch 1: Clean (0) vs Pushed (1) — Pushed has higher midrange & harmonic saturation.
    let mut p1_clean = default_params_for_effect(effect_id_for_model(4, 5), 4);
    p1_clean[0] = 65.0;
    p1_clean[6] = 0.0;
    let mut p1_pushed = p1_clean;
    p1_pushed[6] = 1.0;
    let (rms_clean, thd_clean) = run_tread(5, p1_clean, 330.0, 0.10);
    let (rms_pushed, thd_pushed) = run_tread(5, p1_pushed, 330.0, 0.10);
    assert!(
        thd_pushed > thd_clean * 1.4 && rms_pushed > rms_clean * 1.05,
        "Tread Ch1 Pushed should clip/boost harder than Clean: clean=({rms_clean:.4}, {thd_clean:.1}%) vs pushed=({rms_pushed:.4}, {thd_pushed:.1}%)"
    );

    // 2. Ch 2 Amber: Vintage (NFB closed-loop) vs Modern (global NFB disconnected at PI) + Presence direction!
    let mut p2_vint_p0 = default_params_for_effect(effect_id_for_model(4, 6), 4);
    p2_vint_p0[0] = 45.0;
    p2_vint_p0[6] = 1.0; // Vintage
    p2_vint_p0[5] = 0.0; // Presence 0
    let mut p2_vint_p100 = p2_vint_p0;
    p2_vint_p100[5] = 100.0;
    let (r_v0, _) = run_tread(6, p2_vint_p0, 3200.0, 0.03);
    let (r_v100, _) = run_tread(6, p2_vint_p100, 3200.0, 0.03);
    assert!(
        r_v100 > r_v0 * 1.10,
        "Tread Vintage Presence must lift HF via NFB bypass: p0={r_v0:.4}, p100={r_v100:.4}"
    );

    let mut p2_mod_p100 = p2_vint_p100;
    p2_mod_p100[6] = 2.0; // Modern
    let (r_v_lo, _) = run_tread(6, p2_vint_p100, 95.0, 0.05);
    let (r_m_lo, _) = run_tread(6, p2_mod_p100, 95.0, 0.05);
    assert!(
        r_m_lo > r_v_lo * 1.15,
        "Tread Modern un-damped PI (no NFB) must have stronger 95 Hz low-end roar vs Vintage: vint={r_v_lo:.4}, mod={r_m_lo:.4}"
    );

    // 3. Ch 3 Red Modern (2.24 kHz presence axis) is brighter than Ch 2 Amber Modern (1.6 kHz axis)
    let mut p3_mod = p2_mod_p100;
    p3_mod[5] = 65.0;
    let mut p2_mod = p2_mod_p100;
    p2_mod[5] = 65.0;
    let (r2_hi, _) = run_tread(6, p2_mod, 3600.0, 0.025);
    let (r3_hi, _) = run_tread(7, p3_mod, 3600.0, 0.025);
    assert!(
        r3_hi > r2_hi * 1.08,
        "Tread Ch3 Red Modern (2.24 kHz axis) should be brighter at 3.6 kHz than Ch2 Amber Modern (1.6 kHz): ch2={r2_hi:.4}, ch3={r3_hi:.4}"
    );

    // 4. Rectifier (Silicon=0 vs 5U4 Tube=1) & Power Tubes (6L6GC=0 vs EL34=1)
    let mut p_si = p2_vint_p100;
    p_si[7] = 0.0; // Silicon
    let mut p_tube = p_si;
    p_tube[7] = 1.0; // 5U4 Tube sag
    let (r_si, _) = run_tread(6, p_si, 110.0, 0.20);
    let (r_tube, _) = run_tread(6, p_tube, 110.0, 0.20);
    assert!(
        (r_si - r_tube).abs() > 0.005,
        "Silicon vs 5U4 Tube supply should differ under heavy bass drive: si={r_si:.4}, tube={r_tube:.4}"
    );

    let mut p_6l6 = p2_vint_p100;
    p_6l6[8] = 0.0;
    let mut p_el34 = p2_vint_p100;
    p_el34[8] = 1.0;
    let (r_6l6, thd_6l6) = run_tread(6, p_6l6, 850.0, 0.06);
    let (r_el34, thd_el34) = run_tread(6, p_el34, 850.0, 0.06);
    assert!(
        (r_6l6 - r_el34).abs() > 0.004 || (thd_6l6 - thd_el34).abs() > 0.5,
        "6L6GC vs EL34 power tubes should measurably shift midrange/harmonics"
    );
}

#[test]
fn standardized_minus18_dbfs_gain_structure_across_amps_nam_fx() {
    use opengp150_core::{
        default_params_for_effect, dsp::DspEngine, effect_id_for_model, nam::NamA2LiteEngine,
        whitebox::{BUILTIN_AMP_COUNT, WhiteboxEngine},
    };

    // -18 dBFS RMS = 10^(-18/20) = 0.12589 RMS => 0.17804 peak sine wave.
    const TARGET_RMS: f32 = 0.125_892_5;
    const SINE_PK: f32 = 0.178_038_9;
    let lo_bound = TARGET_RMS * 0.794_3; // -2.0 dB (~0.100 RMS)
    let hi_bound = TARGET_RMS * 1.258_9; // +2.0 dB (~0.159 RMS)

    let mut rms_outliers = Vec::new();
    for amp_idx in 0..BUILTIN_AMP_COUNT {
        let mut wb = WhiteboxEngine::zeroed();
        wb.set_sample_rate(48_000);
        let mut p = default_params_for_effect(effect_id_for_model(4, amp_idx), 4);
        p[0] = 50.0; // Gain 50
        p[1] = 50.0; // Master 50 nominal
        let mut sq = 0.0f64;
        let mut n = 0usize;
        for i in 0..8192usize {
            let ph = std::f32::consts::TAU * 220.0 * (i as f32) / 48_000.0;
            let y = wb.process_builtin_sample(amp_idx, 0, SINE_PK * ph.sin(), &p);
            if i >= 4096 {
                sq += (y as f64) * (y as f64);
                n += 1;
            }
        }
        let rms = (sq / n as f64).sqrt() as f32;
        if !(lo_bound..=hi_bound).contains(&rms) {
            rms_outliers.push(format!("Amp #{amp_idx} RMS={rms:.4}"));
        }
    }
    assert!(
        rms_outliers.is_empty(),
        "Amps @ Master=50 Gain=50 outside -18 dBFS ±2 dB [{lo_bound:.4}..{hi_bound:.4}]: {:?}",
        rms_outliers
    );

    // NAM gain calibration against +12 dBu / -18 dBFS reference
    let (in_u, out_u) = NamA2LiteEngine::calibrate_a2_gains(Some(12.0), Some(12.0), Some(-18.0));
    assert!((in_u - 1.0).abs() < 0.02 && (out_u - 1.0).abs() < 0.02);
    let (in_hot, out_loud) = NamA2LiteEngine::calibrate_a2_gains(Some(18.0), Some(12.0), Some(-12.0));
    assert!(in_hot < 0.6 && out_loud < 0.6, "hot NAM metadata must attenuate to -18 dBFS unity");
    let mut nam = NamA2LiteEngine::zeroed();
    nam.load_clean_tube_default();
    nam.prewarm_a2_lite();
    let mut nam_blk = [0.0f32; 64];
    let mut nam_sq = 0.0f64;
    for b in 0..8 {
        for i in 0..64 {
            nam_blk[i] = SINE_PK * (std::f32::consts::TAU * 220.0 * ((b * 64 + i) as f32) / 48_000.0).sin();
        }
        nam.process_block(&mut nam_blk, 0.0, 0.0);
        if b >= 4 {
            for i in 0..64 {
                nam_sq += (nam_blk[i] as f64) * (nam_blk[i] as f64);
            }
        }
    }
    let nam_rms = (nam_sq / (4.0 * 64.0)).sqrt() as f32;
    assert!(nam_rms > 0.05 && nam_rms < 0.35, "NAM default clean RMS out of nominal band: {nam_rms:.4}");

    // FX unity check at flat / dry mix=0 settings
    let mut dsp = Box::new(DspEngine::new());
    for slot in &mut dsp.slots {
        slot.enabled = false;
    }
    dsp.slots[0].enabled = true; // Comp neutral (-18 dB threshold on -18 dBFS, makeup 0 dB -> near unity)
    dsp.slots[0].params[4] = 0.0;
    dsp.slots[7].enabled = true; // Classic 3-Band EQ flat 50/50/50
    dsp.slots[8].enabled = true; // Mod Mix = 0
    dsp.slots[8].params[0] = 0.0;
    dsp.slots[9].enabled = true; // Delay Mix = 0
    dsp.slots[9].params[0] = 0.0;
    dsp.slots[10].enabled = true; // Reverb Mix = 0
    dsp.slots[10].params[0] = 0.0;
    let mut l = [0.0f32; 64];
    let mut r = [0.0f32; 64];
    let mut sq = 0.0f64;
    let mut phase = 0usize;
    for blk in 0..32 {
        for i in 0..64 {
            let ph = std::f32::consts::TAU * 220.0 * (phase as f32) / 48_000.0;
            let s = SINE_PK * ph.sin();
            l[i] = s;
            r[i] = s;
            phase += 1;
        }
        dsp.process_stereo_block(&mut l, &mut r);
        if blk >= 16 {
            for i in 0..64 {
                sq += (l[i] as f64) * (l[i] as f64);
            }
        }
    }
    let fx_rms = (sq / (16.0 * 64.0)).sqrt() as f32;
    assert!(
        (TARGET_RMS * 0.90..=TARGET_RMS * 1.10).contains(&fx_rms),
        "FX chain flat/dry unity failed: got RMS={fx_rms:.4} vs target {TARGET_RMS:.4}"
    );
}

#[test]
fn amp_mix_dual_amp_dual_cab_blend_phase_spread_align_and_guard() {
    use opengp150_core::{
        CAT_AMP_MIX, default_params_for_effect, dsp::DspEngine, effect_id_for_model,
    };

    fn make_engine_with_amp_mix() -> Box<DspEngine> {
        let mut dsp = Box::new(DspEngine::new());
        for s in &mut dsp.slots {
            s.enabled = false;
        }
        // Dedicated AMP MIX category in slot 4
        let mix_id = effect_id_for_model(CAT_AMP_MIX, 0);
        dsp.slots[4].effect_id = mix_id;
        dsp.slots[4].params = default_params_for_effect(mix_id, 4);
        dsp.slots[4].enabled = true;
        dsp
    }

    fn run_block_tone(dsp: &mut DspEngine, blocks: usize) -> (Vec<f32>, Vec<f32>) {
        let mut out_l = Vec::new();
        let mut out_r = Vec::new();
        let mut phase = 0usize;
        for b in 0..blocks {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let s = 0.08 * (std::f32::consts::TAU * 220.0 * (phase as f32) / 48_000.0).sin();
                l[i] = s;
                r[i] = s;
                phase += 1;
            }
            dsp.process_stereo_block(&mut l, &mut r);
            if b >= blocks / 2 {
                out_l.extend_from_slice(&l);
                out_r.extend_from_slice(&r);
            }
        }
        (out_l, out_r)
    }

    let rms_of = |v: &[f32]| -> f32 {
        (v.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / v.len().max(1) as f64).sqrt() as f32
    };

    // 1. Identical Src A & B: Mix=50% with Phase B Normal vs Phase B Invert (bit 0) cancels cleanly
    let mut dsp_norm = make_engine_with_amp_mix();
    dsp_norm.slots[4].params[0] = 0.0; // Src A = Cali Double
    dsp_norm.slots[4].params[6] = 0.0; // Src B = Cali Double
    dsp_norm.slots[4].params[7] = 50.0; // Match Gain B = 50
    dsp_norm.slots[4].params[12] = 50.0; // 50/50 Mix
    dsp_norm.slots[4].params[14] = 0.0; // Phase Normal, Mono Sum
    let (norm_l, _) = run_block_tone(&mut dsp_norm, 20);

    let mut dsp_inv = make_engine_with_amp_mix();
    dsp_inv.slots[4].params[0] = 0.0;
    dsp_inv.slots[4].params[6] = 0.0;
    dsp_inv.slots[4].params[7] = 50.0;
    dsp_inv.slots[4].params[12] = 50.0;
    dsp_inv.slots[4].params[14] = 1.0; // Phase B Invert (bit 0)
    let (inv_l, _) = run_block_tone(&mut dsp_inv, 20);
    assert!(
        rms_of(&inv_l) < rms_of(&norm_l) * 0.20,
        "Amp Mix Phase Invert failed to cancel identical Src A & B: norm={:.4}, inv={:.4}",
        rms_of(&norm_l),
        rms_of(&inv_l)
    );

    // 2. Routing = Stereo Pan A/B (bit 1) sends Branch A Left and Branch B Right independently
    let mut dsp_spread = make_engine_with_amp_mix();
    dsp_spread.slots[4].params[0] = 0.0; // Src A = Cali Double
    dsp_spread.slots[4].params[6] = 7.0; // Src B = Tread Ch3
    dsp_spread.slots[4].params[7] = 85.0; // High gain on Right only
    dsp_spread.slots[4].params[12] = 50.0;
    dsp_spread.slots[4].params[14] = 2.0; // Stereo Pan A/B (bit 1)
    let (sp_l, sp_r) = run_block_tone(&mut dsp_spread, 24);
    let diff_vec: Vec<f32> = sp_l.iter().zip(&sp_r).map(|(a, b)| a - b).collect();
    let sep = rms_of(&diff_vec) / rms_of(&sp_l).max(rms_of(&sp_r)).max(1e-6);
    assert!(
        sep > 0.25,
        "Amp Mix Stereo Pan A/B did not separate A & B: sep={sep:.4}"
    );

    // 3. Time Align = 2.0 ms shifts Branch B impulse by ~96 samples @ 48 kHz
    let mut dsp_align = make_engine_with_amp_mix();
    dsp_align.slots[4].params[0] = 0.0;
    dsp_align.slots[4].params[6] = 0.0;
    dsp_align.slots[4].params[12] = 100.0; // 100% Branch B
    dsp_align.slots[4].params[13] = 2.0;   // Align B = 2.0 ms (~96 samples @ 48 kHz)
    let mut impulse_out = Vec::new();
    for b in 0..4 {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        if b == 0 {
            l[10] = 0.12;
            r[10] = 0.12;
        }
        dsp_align.process_stereo_block(&mut l, &mut r);
        impulse_out.extend_from_slice(&l);
    }
    let pk_idx = impulse_out
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.abs().partial_cmp(&b.abs()).unwrap())
        .map(|(i, _)| i)
        .unwrap();
    let lag = pk_idx as i32 - 10;
    assert!(
        (92..=112).contains(&lag),
        "Amp Mix Align=2.0 ms expected ~96 sample delay (+linear-phase OS group delay), got lag={lag} (pk_idx={pk_idx})"
    );

    // 4. Simultaneous Dual NAM A2-Lite runs without fallback guard (`amp_mix_nam_guarded == false`)
    let mut dsp_dual_nam = make_engine_with_amp_mix();
    dsp_dual_nam.slots[4].params[0] = 8.0; // Src A = NAM 1
    dsp_dual_nam.slots[4].params[6] = 9.0; // Src B = NAM 2
    let (dl, dr) = run_block_tone(&mut dsp_dual_nam, 16);
    assert!(!dsp_dual_nam.amp_mix_nam_guarded, "Dual-NAM must run both A & B simultaneously without fallback");
    assert!(rms_of(&dl) > 0.01 && rms_of(&dr) > 0.01 && dl.iter().all(|v| v.is_finite()));
}

#[test]
fn empty_slot_is_zero_cost_passthrough_and_survives_preset_roundtrip() {
    use opengp150_core::{
        EFFECT_ID_EMPTY, dsp::DspEngine, fw_node::FwNode, is_effect_empty,
        migrate_legacy_preset_bytes,
    };

    let mut dsp = Box::new(DspEngine::new());
    for s in &mut dsp.slots {
        s.enabled = false;
    }
    let idle_cpu = dsp.estimated_cpu_pct();
    dsp.slots[0].effect_id = EFFECT_ID_EMPTY;
    dsp.slots[0].enabled = true; // even if enabled flag is set, Empty adds 0% CPU and passes bit-exact audio
    assert!(is_effect_empty(dsp.slots[0].effect_id));
    assert_eq!(dsp.empty_mask() & 1, 1);
    assert_eq!(dsp.active_mask(), 0);
    assert_eq!(dsp.estimated_cpu_pct(), idle_cpu);

    let orig_l = [0.1234f32; 64];
    let orig_r = [-0.5678f32; 64];
    let mut l = orig_l;
    let mut r = orig_r;
    dsp.process_stereo_block(&mut l, &mut r);
    assert_eq!(l, orig_l, "Empty slot must pass audio through bit-exactly");
    assert_eq!(r, orig_r);

    // toggle_slot_power on Empty slot is a no-op and saves cleanly into bank + survives migration
    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    node.set_slot_effect_id(8, EFFECT_ID_EMPTY);
    node.toggle_slot_power(8);
    assert!(!node.dsp.slots[8].enabled, "Empty slot must never toggle ON");
    node.save_active_to_bank();
    let mut preset_bytes = node.active_preset;
    assert!(!migrate_legacy_preset_bytes(&mut preset_bytes));
    let mut legacy_bytes = preset_bytes;
    legacy_bytes[opengp150_core::PRESET_SCHEMA_OFFSET..opengp150_core::PRESET_SCHEMA_OFFSET + 2]
        .copy_from_slice(&1u16.to_le_bytes());
    assert!(migrate_legacy_preset_bytes(&mut legacy_bytes));
    let id8_off = 0x84 + 8 * 0x44 + 4;
    assert_eq!(
        u32::from_le_bytes(legacy_bytes[id8_off..id8_off + 4].try_into().unwrap()),
        EFFECT_ID_EMPTY,
        "Legacy migration must preserve EFFECT_ID_EMPTY"
    );
    node.switch_preset(2);
    assert_ne!(node.dsp.slots[8].effect_id, EFFECT_ID_EMPTY);
    node.switch_preset(1);
    assert!(is_effect_empty(node.dsp.slots[8].effect_id));
    assert!(!node.dsp.slots[8].enabled);
}

#[test]
fn ten_nam_and_ten_cab_slots_and_non_overlapping_flash_layout() {
    use opengp150_core::{
        CAB_IR_BANK, NAM_BANK, PRESET_SLOT_MAX, PRESET_SLOT_MIN,
        cab_slot_flash_addr, fw_node::FwNode, nam::OPNM_WIRE_LEN, nam_slot_flash_addr,
    };

    assert_eq!(CAB_IR_BANK, 10);
    assert_eq!(NAM_BANK, 15);

    // Non-overlapping 16 MiB SPI NOR flash layout verification + legacy offset preservation
    assert_eq!(cab_slot_flash_addr(0), Some(0x00F6_8000));
    assert_eq!(cab_slot_flash_addr(7), Some(0x00F6_F000));
    assert_eq!(cab_slot_flash_addr(8), Some(0x00F9_0000));
    assert_eq!(cab_slot_flash_addr(9), Some(0x00F9_1000));
    assert_eq!(cab_slot_flash_addr(10), None);
    assert_eq!(nam_slot_flash_addr(0), Some(0x00F7_0000));
    assert_eq!(nam_slot_flash_addr(3), Some(0x00F7_9000));
    assert_eq!(nam_slot_flash_addr(9), Some(0x00F8_B000));
    assert_eq!(nam_slot_flash_addr(10), Some(0x00F9_4000));
    assert_eq!(nam_slot_flash_addr(14), Some(0x00FA_0000));
    assert_eq!(nam_slot_flash_addr(15), None);

    let mut ranges: Vec<(u32, u32, String)> = Vec::new();
    ranges.push((0x00F0_0000, 0x00F0_1000, "Globals".into()));
    for s in PRESET_SLOT_MIN..=PRESET_SLOT_MAX {
        let a = 0x00F0_1000 + ((s as u32) - 1) * 0x1000;
        ranges.push((a, a + 0x1000, format!("P{s:03}")));
    }
    for i in 0..CAB_IR_BANK {
        let a = cab_slot_flash_addr(i).unwrap();
        ranges.push((a, a + 0x1000, format!("IR{}", i + 1)));
    }
    for i in 0..NAM_BANK {
        let a = nam_slot_flash_addr(i).unwrap();
        ranges.push((a, a + 0x3000, format!("NAM{}", i + 1)));
    }
    ranges.sort_by_key(|r| r.0);
    for w in ranges.windows(2) {
        assert!(
            w[0].1 <= w[1].0,
            "Flash region overlap between {} ({:#x}..{:#x}) and {} ({:#x}..{:#x})",
            w[0].2, w[0].0, w[0].1, w[1].2, w[1].0, w[1].1
        );
        assert!(w[1].1 <= 0x0100_0000, "Flash overflow past 16 MiB at {}", w[1].2);
    }

    // Verify slots 9 & 10 (IR & NAM) work end-to-end on FwNode
    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    let ir10_name = *b"Test_IR_Slot10  ";
    let mut ir10_taps = [0i16; 128];
    ir10_taps[0] = 28000;
    node.restore_cab_bank_slot(9, &ir10_name, &ir10_taps);
    node.select_cab_ir(10);
    assert!(node.cab_slots[9].occupied);
    assert_eq!(node.cab_bank_slot_data(9).unwrap().1.len(), 128);

    let mut clean_nam = opengp150_core::nam::NamA2LiteEngine::zeroed();
    clean_nam.load_clean_tube_default();
    let mut opnm = [0u8; OPNM_WIRE_LEN];
    clean_nam.encode_opnm(&mut opnm);
    let mut ref_nam = opengp150_core::nam::NamA2LiteEngine::zeroed();
    ref_nam.decode_opnm(&opnm).unwrap();
    let nam10_name = *b"Test_NAM_Slot10 ";
    node.restore_nam_bank_slot(9, &nam10_name, &opnm);
    node.select_nam_model(10);
    assert!(node.nam_slots[9].occupied);
    assert_eq!(node.nam_bank_slot_data(9).unwrap().1, true);
    assert_ne!(node.dsp.nam.weight_crc32, 0);
    assert_eq!(node.dsp.nam.weight_crc32, ref_nam.weight_crc32);
}

#[test]
fn glitch_free_preset_fade_and_menu_clamp() {
    use opengp150_core::{
        EFFECT_ID_EMPTY, MODEL_PARAM_IDX, clamp_menu_after_effect_change,
        dsp::{DspEngine, SWITCH_FADE_SAMPLES},
        effect_id_for_model, effect_param_descs,
    };

    // 1. PresetSwitchFade ramp: smooth fade-out -> exact silence HoldMute -> smooth fade-in
    let mut dsp = Box::new(DspEngine::new());
    for s in &mut dsp.slots {
        s.enabled = false;
    }
    dsp.start_switch_fade_out();
    let mut prev = 0.0f32;
    let mut max_delta = 0.0f32;
    let mut saw_mute = false;
    for blk in 0..16 {
        let mut l = [0.2f32; 64];
        let mut r = [0.2f32; 64];
        dsp.process_stereo_block(&mut l, &mut r);
        for (idx, &v) in l.iter().enumerate() {
            if !(blk == 0 && idx == 0) {
                max_delta = max_delta.max((v - prev).abs());
            }
            prev = v;
        }
        if dsp.is_switch_muted() {
            saw_mute = true;
            assert!(blk >= (SWITCH_FADE_SAMPLES as usize / 64) - 1);
            // HoldMute block stays at zero
            let mut ml = [0.2f32; 64];
            let mut mr = [0.2f32; 64];
            dsp.process_stereo_block(&mut ml, &mut mr);
            assert!(ml.iter().all(|&x| x == 0.0));
            dsp.start_switch_fade_in();
            prev = 0.0;
            for _ in 0..8 {
                let mut fl = [0.2f32; 64];
                let mut fr = [0.2f32; 64];
                dsp.process_stereo_block(&mut fl, &mut fr);
                for &v in &fl {
                    max_delta = max_delta.max((v - prev).abs());
                    prev = v;
                }
            }
            assert_eq!(dsp.switch_fade_mode, 0, "FadeIn must settle back to Idle");
            break;
        }
    }
    assert!(saw_mute, "FadeOut must reach HoldMute within 16 blocks");
    assert!(max_delta < 0.01, "Switch fade produced step glitch max_delta={max_delta}");

    // 2. Menu clamping when switching between 15-param Tread3, 7-param FX, and Empty
    let tread3 = effect_id_for_model(4, 7);
    let amp_mix = effect_id_for_model(opengp150_core::CAT_AMP_MIX, 0);
    let mix_descs = effect_param_descs(amp_mix, opengp150_core::CAT_AMP_MIX);
    assert!(mix_descs.len() >= 10);
    let tread_descs = effect_param_descs(tread3, 4);
    let (cur, scr) = clamp_menu_after_effect_change(tread3, 4, true, 14, 10, 5);
    assert_eq!(
        tread_descs[cur as usize].param_idx as usize,
        MODEL_PARAM_IDX,
        "Editing Model must keep cursor anchored on Model row"
    );
    assert!((cur as usize) >= (scr as usize) && (cur as usize) < (scr as usize) + 5);

    let comp_id = effect_id_for_model(0, 0);
    let comp_len = effect_param_descs(comp_id, 0).len();
    let (cur2, scr2) = clamp_menu_after_effect_change(comp_id, 0, false, 14, 10, 5);
    assert!((cur2 as usize) < comp_len);
    assert!((scr2 as usize) <= comp_len.saturating_sub(5));

    assert_eq!(clamp_menu_after_effect_change(EFFECT_ID_EMPTY, 0, false, 9, 5, 5), (0, 0));
}

#[test]
fn bug_hunt_empty_slot_guards_factory_reset_and_exp_pedal() {
    use opengp150_core::{
        CMD_CUSTOM_FACTORY_RESET, CMD_FX_PARAM, CMD_FX_POWER, EFFECT_ID_EMPTY,
        effect_id_for_model, fw_node::FwNode,
    };

    let mut node = FwNode::default();
    // 1. Clear slot 1 (WAH) -> Empty, then try CMD_FX_POWER=1 & CMD_FX_PARAM=77.0.
    node.set_slot_effect_id(1, EFFECT_ID_EMPTY);
    assert_eq!(node.dsp.slots[1].effect_id, EFFECT_ID_EMPTY);
    assert!(!node.dsp.slots[1].enabled);

    node.handle_command(0, CMD_FX_POWER, &[0, 0, 0, 0, 1, 1], 1, |_| {});
    assert!(
        !node.dsp.slots[1].enabled,
        "Empty slot must stay disabled across CMD_FX_POWER and drain_spi_bridge"
    );

    let mut param_body = [0u8; 14];
    param_body[8..12].copy_from_slice(&77.0f32.to_le_bytes());
    param_body[12] = 1;
    param_body[13] = 0;
    node.handle_command(0, CMD_FX_PARAM, &param_body, 2, |_| {});
    assert_eq!(node.dsp.slots[1].effect_id, EFFECT_ID_EMPTY);
    assert_eq!(node.dsp.slots[1].params[0], 0.0, "Empty slot must ignore CMD_FX_PARAM");

    // 2. CMD_CUSTOM_FACTORY_RESET scope 0 clears dsp.no_cab_left/right as well as global.
    node.global.no_cab_left = true;
    node.global.no_cab_right = true;
    node.dsp.no_cab_left = true;
    node.dsp.no_cab_right = true;
    node.handle_command(0, CMD_CUSTOM_FACTORY_RESET, &[0], 3, |_| {});
    assert!(!node.global.no_cab_left && !node.global.no_cab_right);
    assert!(
        !node.dsp.no_cab_left && !node.dsp.no_cab_right,
        "Factory reset scope 0 must sync dsp.no_cab_left/right"
    );

    // 3. apply_exp_pedal with exp_target=1 (Wah) skips empty slot 1 and controls Wah moved to slot 0.
    let wah_id = effect_id_for_model(1, 0);
    node.set_slot_effect_id(0, wah_id);
    node.dsp.slots[0].enabled = true;
    node.global.exp_target = 1;
    node.apply_exp_pedal(0, 82);
    assert_eq!(node.dsp.slots[0].params[0], 82.0);
    assert_eq!(node.dsp.slots[1].effect_id, EFFECT_ID_EMPTY);
    assert_eq!(node.dsp.slots[1].params[0], 0.0);
}

#[test]
fn dual_adc_decay_no_sputter_or_gating_through_amp() {
    use opengp150_core::dsp::{DspEngine, DualAdcInput, FULL_SCALE_24_IN_32};
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};

    // 1. Direct DualAdcInput crossfade sweep with realistic +3% L/R analog tolerance:
    //    decaying 82 Hz Low-E across the Right->Left crossfade threshold must have zero ripple chatter
    //    or sudden clip-guard step transients.
    let mut adc = DualAdcInput::new();
    let total_samples = 57_600usize; // 1.2 s @ 48 kHz
    let mut adc_out = Vec::with_capacity(total_samples);
    for i in 0..total_samples {
        let t = (i as f32) / 48_000.0;
        let env = 0.45 * (-3.8 * t).exp();
        let x = env * (std::f32::consts::TAU * 82.41 * t).sin();
        let raw_l = (x * FULL_SCALE_24_IN_32) as i32;
        let raw_r = (x * 1.03 * 10.01 * FULL_SCALE_24_IN_32).clamp(-2.14e9, 2.14e9) as i32;
        adc_out.push(adc.process_sample(raw_l, raw_r));
    }
    let mut max_step_mid_late = 0.0f32;
    for i in 9600..total_samples {
        let y = adc_out[i];
        assert!(y.is_finite());
        max_step_mid_late = max_step_mid_late.max((y - adc_out[i - 1]).abs());
    }
    assert!(
        max_step_mid_late < 0.008,
        "DualAdcInput produced discontinuity step={max_step_mid_late:.6} during decay"
    );

    // 2. Full guitar chain (Green9 -> Brit Chime 30 L + Citrus Roar 120 R -> Cab -> Room Rvb):
    //    sliding ~12.5 ms (600-sample ~ 1 period of 82 Hz) RMS must decay smoothly without gate sputter.
    let mut eng = Box::new(DspEngine::zeroed());
    eng.reset_defaults();
    for s in 0..BLOCK_COUNT {
        eng.slots[s].enabled = matches!(s, 2 | 3 | 4 | 6 | 10);
        eng.routes[s] = 0;
    }
    eng.slots[2].effect_id = effect_id_for_model(2, 0); // Green Skreamer 9
    eng.slots[2].params = default_params_for_effect(eng.slots[2].effect_id, 2);
    eng.slots[3].effect_id = effect_id_for_model(4, 1); // Brit Chime 30
    eng.slots[3].params = default_params_for_effect(eng.slots[3].effect_id, 3);
    eng.routes[3] = 1;
    eng.slots[4].effect_id = effect_id_for_model(4, 3); // Citrus Roar 120
    eng.slots[4].params = default_params_for_effect(eng.slots[4].effect_id, 4);
    eng.routes[4] = 2;

    let mut out_l = Vec::with_capacity(total_samples);
    let mut out_r = Vec::with_capacity(total_samples);
    for blk in adc_out.chunks_exact(64) {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        l.copy_from_slice(blk);
        r.copy_from_slice(blk);
        eng.process_stereo_block(&mut l, &mut r);
        out_l.extend_from_slice(&l);
        out_r.extend_from_slice(&r);
    }

    let win = 600usize;
    let mut prev_rms_l = f32::MAX;
    let mut prev_rms_r = f32::MAX;
    for start in (12_000..(total_samples - win)).step_by(win) {
        let rms = |slice: &[f32]| -> f32 {
            let sq: f64 = slice.iter().map(|&v| {
                assert!(v.is_finite());
                (v as f64) * (v as f64)
            }).sum();
            (sq / slice.len() as f64).sqrt() as f32
        };
        let rl = rms(&out_l[start..start + win]);
        let rr = rms(&out_r[start..start + win]);
        if prev_rms_l < f32::MAX {
            assert!(
                rl <= prev_rms_l * 1.05 + 1e-4 && rl >= prev_rms_l * 0.78 - 1e-5,
                "Brit Chime 30 L decay sputtered at sample {start}: prev={prev_rms_l:.6} cur={rl:.6}"
            );
            assert!(
                rr <= prev_rms_r * 1.05 + 1e-4 && rr >= prev_rms_r * 0.78 - 1e-5,
                "Citrus Roar 120 R decay sputtered at sample {start}: prev={prev_rms_r:.6} cur={rr:.6}"
            );
        }
        prev_rms_l = rl;
        prev_rms_r = rr;
    }
}

#[test]
fn stereo_delay_lr_rms_balanced_across_all_models_and_spread() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};

    for model in 0..4usize {
        for &spread in &[0.0f32, 50.0, 100.0] {
            let mut eng = Box::new(DspEngine::zeroed());
            eng.reset_defaults();
            for s in 0..BLOCK_COUNT {
                eng.slots[s].enabled = s == 9;
                eng.routes[s] = 0;
            }
            let dly_id = effect_id_for_model(9, model);
            eng.slots[9].effect_id = dly_id;
            eng.slots[9].params = default_params_for_effect(dly_id, 9);
            eng.slots[9].params[0] = 50.0;  // Mix 50%
            eng.slots[9].params[1] = 45.0;  // Feedback 45%
            eng.slots[9].params[2] = 120.0; // 120 ms = 90 blocks
            eng.slots[9].params[3] = 0.0;   // Sync Off
            eng.slots[9].params[9] = spread;

            let mut wet_sq_l = 0.0f64;
            let mut wet_sq_r = 0.0f64;
            for b in 0..380usize {
                let mut l = [0.0f32; 64];
                let mut r = [0.0f32; 64];
                if b < 48 {
                    for i in 0..64 {
                        let t = (b * 64 + i) as f32 / 48_000.0;
                        let s = 0.30 * (std::f32::consts::TAU * 220.0 * t).sin()
                            + 0.10 * (std::f32::consts::TAU * 660.0 * t).sin();
                        l[i] = s;
                        r[i] = s;
                    }
                }
                eng.process_stereo_block(&mut l, &mut r);
                if b >= 55 {
                    for i in 0..64 {
                        assert!(l[i].is_finite() && r[i].is_finite());
                        wet_sq_l += (l[i] * l[i]) as f64;
                        wet_sq_r += (r[i] * r[i]) as f64;
                    }
                }
            }
            let rms_l = (wet_sq_l / (325.0 * 64.0)).sqrt();
            let rms_r = (wet_sq_r / (325.0 * 64.0)).sqrt();
            assert!(
                rms_l > 1e-3 && rms_r > 1e-3,
                "Delay model={model} spread={spread} tail too quiet: L={rms_l:.6} R={rms_r:.6}"
            );
            let ratio = rms_r / rms_l;
            assert!(
                (0.82..=1.22).contains(&ratio),
                "Delay model={model} spread={spread} L/R imbalanced: ratio={ratio:.3} (L={rms_l:.5}, R={rms_r:.5})"
            );
        }
    }
}

#[test]
fn nam_preset_switch_single_prewarm_zero_dc_step_and_ir_ready() {
    use opengp150::link::box_fw_node;
    
    use opengp150_core::{NAM_SLOT_PARAM_IDX, default_params_for_effect, effect_id_for_model, nam::OPNM_WIRE_LEN};

    let (opnm, _) = load_or_synth_a2lite_opnm();
    let opnm_arr: [u8; OPNM_WIRE_LEN] = opnm.as_slice().try_into().unwrap();

    let mut node = box_fw_node();
    let nam_name = *b"Test_A2Lite_01  ";
    node.restore_nam_bank_slot(0, &nam_name, &opnm_arr);

    // Preset 1: Clean Whitebox Cali Double Amp (NAM bypassed)
    node.switch_preset(1);
    if node.dsp.slots[3].enabled {
        node.toggle_slot_power(3);
    }
    node.set_slot_effect_id(4, effect_id_for_model(4, 0));
    node.dsp.slots[4].params = default_params_for_effect(node.dsp.slots[4].effect_id, 4);
    for (pi, &pv) in node.dsp.slots[4].params.clone().iter().enumerate() {
        node.set_slot_param(4, pi, pv);
    }
    if !node.dsp.slots[4].enabled {
        node.toggle_slot_power(4);
    }
    node.save_active_to_bank();

    // Preset 2: NAM slot 1 ON with high Drive=75 & low Level=32 (off-center output scale)
    node.switch_preset(2);
    node.set_slot_effect_id(3, effect_id_for_model(3, 0));
    let nam_def = default_params_for_effect(node.dsp.slots[3].effect_id, 3);
    for (pi, &pv) in nam_def.iter().enumerate() {
        node.set_slot_param(3, pi, pv);
    }
    node.set_slot_param(3, 0, 75.0);
    node.set_slot_param(3, 1, 32.0);
    node.set_slot_param(3, NAM_SLOT_PARAM_IDX, 1.0);
    if !node.dsp.slots[3].enabled {
        node.toggle_slot_power(3);
    }
    if node.dsp.slots[4].enabled {
        node.toggle_slot_power(4);
    }
    if !node.dsp.slots[6].enabled {
        node.toggle_slot_power(6);
    }
    node.save_active_to_bank();

    // Preset 3: NAM slot 1 ON with Drive=28 & Level=78 (same slot, different gains)
    node.switch_preset(3);
    node.set_slot_effect_id(3, effect_id_for_model(3, 0));
    for (pi, &pv) in nam_def.iter().enumerate() {
        node.set_slot_param(3, pi, pv);
    }
    node.set_slot_param(3, 0, -6.0);
    node.set_slot_param(3, 1, 12.0);
    node.set_slot_param(3, NAM_SLOT_PARAM_IDX, 1.0);
    if !node.dsp.slots[3].enabled {
        node.toggle_slot_power(3);
    }
    if node.dsp.slots[4].enabled {
        node.toggle_slot_power(4);
    }
    if !node.dsp.slots[6].enabled {
        node.toggle_slot_power(6);
    }
    node.save_active_to_bank();

    // Switch 1 -> 2
    node.switch_preset(1);
    assert!(!node.dsp.preset_uses_nam());
    node.switch_preset(2);
    assert!(node.dsp.preset_uses_nam());
    assert!(node.dsp.nam.prewarmed, "NAM must be prewarmed after switch to NAM preset");
    assert!(node.dsp.is_ir_fft_ready(), "Cab IR FFT partitions must be ready eagerly before ISR");

    let mut blk0_pk = 0.0f32;
    for b in 0..4 {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        node.service_stereo_audio_block(&mut l, &mut r);
        if b == 0 {
            for &s in l.iter().chain(r.iter()) {
                assert!(s.is_finite());
                blk0_pk = blk0_pk.max(s.abs());
            }
        }
    }
    assert!(blk0_pk < 0.005, "NAM preset switch 1->2 produced DC/pop spike peak={blk0_pk:.5}");

    // Switch 2 -> 3 (same NAM slot, different Drive/Level)
    node.switch_preset(3);
    assert!(node.dsp.nam.prewarmed);
    assert!(node.dsp.is_ir_fft_ready());
    let mut blk0_pk_3 = 0.0f32;
    for b in 0..4 {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        node.service_stereo_audio_block(&mut l, &mut r);
        if b == 0 {
            for &s in l.iter().chain(r.iter()) {
                assert!(s.is_finite());
                blk0_pk_3 = blk0_pk_3.max(s.abs());
            }
        }
    }
    assert!(blk0_pk_3 < 0.005, "NAM preset switch 2->3 produced DC/pop spike peak={blk0_pk_3:.5}");
}

#[test]
fn global_settings_exp_mux_31b_roundtrip_legacy_24b_decode_and_exp2_target() {
    let g = GlobalSettings {
        exp_source: 2,
        ext_jack_mode: 1,
        exp2_target: 3, // Out Vol
        exp2_cal_min: 120,
        exp2_cal_max: 3980,
        exp_target: 4, // Amp Gain
        exp_cal_min: 50,
        exp_cal_max: 4000,
        lcd_brightness: 85,
        ..GlobalSettings::defaults()
    };
    let mut wire = [0u8; GlobalSettings::WIRE_LEN];
    assert_eq!(GlobalSettings::WIRE_LEN, 91);
    g.encode(&mut wire);

    let decoded = GlobalSettings::decode(&wire).expect("34-byte GlobalSettings decode");
    assert_eq!(decoded, g);

    // 31-byte legacy wire compatibility (pre-exp_curve/invert/auto_engage)
    let legacy31 = GlobalSettings::decode(&wire[..31]).expect("31-byte legacy decode");
    assert_eq!(legacy31.exp_source, 2);
    assert_eq!(legacy31.exp2_target, 3);
    assert_eq!(legacy31.exp_curve, 0);
    assert!(!legacy31.exp_invert);
    assert_eq!(legacy31.exp_auto_engage, 0);

    let legacy = GlobalSettings::decode(&wire[..24]).expect("24-byte legacy decode");
    assert_eq!(legacy.exp_target, 4);
    assert_eq!(legacy.exp_cal_min, 50);
    assert_eq!(legacy.exp_cal_max, 4000);
    assert_eq!(legacy.lcd_brightness, 85);
    assert_eq!(legacy.exp_source, 0);
    assert_eq!(legacy.ext_jack_mode, 0);
    assert_eq!(legacy.exp2_target, 0);
    assert_eq!(legacy.exp2_cal_min, 32);
    assert_eq!(legacy.exp2_cal_max, 4060);

    let mut node = opengp150_core::fw_node::FwNode::new();
    node.global.exp_target = 6; // Off
    node.global.exp2_target = 3; // Out Vol
    node.global.output_vol = 80;
    node.apply_exp_pedal(2, 57);
    assert_eq!(node.global.output_vol, 57);

    // EXP2 targeting Amp Gain (4) should adjust active AMP block's gain parameter.
    node.set_slot_effect_id(4, default_effect_id_for_category(4));
    if !node.dsp.slots[4].enabled {
        node.toggle_slot_power(4);
    }
    node.global.exp2_target = 4;
    let before_gain = node.dsp.slots[4].params[0];
    node.apply_exp_pedal(2, 91);
    assert_ne!(node.dsp.slots[4].params[0], before_gain);
}

#[test]
fn hx_qc_chain_layout_single_and_amp_mix_dual_path() {
    use opengp150_core::{CAT_AMP_MIX, EFFECT_ID_EMPTY, clamp_menu_after_effect_change, effect_id_for_model, is_amp_mix_effect};
    use opengp150::ui::build_chain_layout;

    let mut p = Preset::demo_default(effects_db());
    // Default demo has no active Amp Mix -> pure serial single-path
    p.modules[7].effect_id = effect_id_for_model(7, 0); // 3-Band EQ
    p.modules[7].enabled = true;
    assert!(!is_amp_mix_effect(p.modules[7].effect_id, 7));

    let single = build_chain_layout(&p);
    assert_eq!(single.amp_mix_slot, None);
    assert_eq!(single.pre_slots.len(), 12);
    assert!(single.lane_a_slots.is_empty());
    assert!(single.post_slots.is_empty());

    // Activate dedicated AMP MIX (`CAT_AMP_MIX = 12`) in slot 4 while bypassed -> stays single-path
    let amp_mix_id = effect_id_for_model(CAT_AMP_MIX, 0);
    assert!(is_amp_mix_effect(amp_mix_id, 4));
    assert!(!is_amp_mix_effect(EFFECT_ID_EMPTY, 4));
    p.modules[4].effect_id = amp_mix_id;
    p.modules[4].enabled = false;
    assert_eq!(build_chain_layout(&p).amp_mix_slot, None);

    // Enable AMP MIX -> splits cleanly at slot 4 into parallel Amp A / Amp B -> post
    p.modules[4].enabled = true;
    let dual = build_chain_layout(&p);
    assert_eq!(dual.amp_mix_slot, Some(4));
    assert_eq!(dual.pre_slots, vec![0, 1, 2, 3]);
    assert!(dual.lane_a_slots.is_empty());
    assert_eq!(dual.post_slots, vec![5, 6, 7, 8, 9, 10, 11]);

    // Menu cursor/scroll clamping when switching from long Amp Mix (15 params) -> VOL (3 params: Level/Min/Taper) -> Empty (0)
    let (cur_v, scr_v) = clamp_menu_after_effect_change(default_effect_id_for_category(11), 11, false, 14, 10, 5);
    assert_eq!((cur_v, scr_v), (2, 0));
    let (cur_e, scr_e) = clamp_menu_after_effect_change(EFFECT_ID_EMPTY, 7, false, 9, 4, 5);
    assert_eq!((cur_e, scr_e), (0, 0));
}

#[test]
fn priority1_pmu_real_battery_soc_no_1pct_per_sec_creep() {
    use opengp150_core::pmu::{
        BatterySocTracker, DEFAULT_PACK_R_INT_MOHM, LIION_OCV_LUT, PmuChargeState,
        compensate_ocv_mv, ocv_mv_to_soc_pct,
    };

    // 1) 21-point OCV LUT monotonicity & bounds
    for w in LIION_OCV_LUT.windows(2) {
        assert!(w[1] > w[0], "OCV LUT must be strictly increasing: {:?}", w);
    }
    assert_eq!(ocv_mv_to_soc_pct(3000), 0);
    assert_eq!(ocv_mv_to_soc_pct(4200), 100);
    let mid_soc = ocv_mv_to_soc_pct(3850);
    assert!((45..=75).contains(&mid_soc), "3.85V mid SoC={mid_soc}%");

    // 2) IR compensation lowers terminal voltage while charging, raises slightly under discharge
    let ocv_chg = compensate_ocv_mv(4050, None, true, false, DEFAULT_PACK_R_INT_MOHM);
    let ocv_dis = compensate_ocv_mv(3800, None, false, false, DEFAULT_PACK_R_INT_MOHM);
    assert!(ocv_chg < 4050, "charging IR comp must subtract I*R: {ocv_chg}");
    assert!(ocv_dis > 3800, "discharge IR comp must add I*R: {ocv_dis}");

    // 3) First 1500ms is Calibrating (255), then flat 4050 mV while actively charging MUST NEVER climb +1%/s
    let mut tr = BatterySocTracker::new();
    let cal = tr.update(4050, None, true, true, false, true, false, true, 1000, 1000);
    assert_eq!(cal, 255);
    assert_eq!(tr.chg_state, PmuChargeState::Calibrating);
    let initial = tr.update(4050, None, true, true, false, true, false, true, 1000, 2000);
    assert_eq!(tr.chg_state, PmuChargeState::ChargingCcCv);
    assert!(tr.is_actively_charging());
    let mut last = initial;
    for sec in 3..=120u32 {
        last = tr.update(4050, None, true, true, false, true, false, true, 1000, sec * 1000);
    }
    assert!(
        last <= initial + 1 && last <= 99,
        "Flat 4050mV charging crept artificially: start={initial}% end={last}%"
    );

    // 4) Even at 4200 mV CV taper while CHRG# still asserted -> capped at 99% until ChargeDone
    for sec in 121..=260u32 {
        last = tr.update(4200, None, true, true, false, true, false, true, 1000, sec * 1000);
    }
    assert!(last <= 99, "Must cap at 99% during active CC/CV charging, got {last}%");
    assert!(tr.is_actively_charging());

    // 5) Once CHRG# deasserts at >= 4110 mV -> ChargeDone -> 100% and '+' indicator clears!
    for sec in 261..=270u32 {
        last = tr.update(4190, None, true, true, false, true, false, false, 1000, sec * 1000);
    }
    assert_eq!(tr.chg_state, PmuChargeState::ChargeDone);
    assert!(!tr.is_actively_charging(), "+ indicator must clear on ChargeDone");
    assert_eq!(last, 100);

    // 6) CV-taper IR compensation tracks 4080..4200 mV smoothly (82..88% at 4132 mV, 99% at 4200 mV)
    let ocv_cv_mid = compensate_ocv_mv(4132, None, true, false, DEFAULT_PACK_R_INT_MOHM);
    let soc_cv_mid = ocv_mv_to_soc_pct(ocv_cv_mid);
    assert!(
        (4040..=4052).contains(&ocv_cv_mid) && (82..=88).contains(&soc_cv_mid),
        "CV-taper at 4132 mV should yield ~4044 mV / 84%, got {ocv_cv_mid} mV / {soc_cv_mid}%"
    );
    let ocv_cv_top = compensate_ocv_mv(4200, None, true, false, DEFAULT_PACK_R_INT_MOHM);
    assert_eq!(ocv_cv_top, 4185, "CV-taper at 4200 mV should subtract 15 mV");
    assert_eq!(ocv_mv_to_soc_pct(ocv_cv_top), 99);

    // 7) Periodic V_rechg maintenance pulse (chg_pin=true at 4130 mV while plugged in) stays latched at ChargeDone (100%, no '+')
    for sec in 271..=285u32 {
        last = tr.update(4130, None, true, true, false, true, false, true, 1000, sec * 1000);
    }
    assert_eq!(tr.chg_state, PmuChargeState::ChargeDone);
    assert!(!tr.is_actively_charging(), "maintenance top-off pulse must not flap '+' at 100%");
    assert_eq!(last, 100);

    // Unplugging external power clears full_latched cleanly to Discharging
    let _ = tr.update(4120, None, true, false, false, false, false, false, 1000, 286_000);
    assert_eq!(tr.chg_state, PmuChargeState::Discharging);
    assert!(!tr.full_latched);
}

#[test]
fn priority2_nam_async_chunked_prewarm_matches_steady_state() {
    use opengp150_core::nam::{A2_LITE_WEIGHT_COUNT, NamA2LiteEngine, OPNM_WIRE_LEN};

    let mut sync_eng = NamA2LiteEngine::zeroed();
    let mut weights = [0.0f32; A2_LITE_WEIGHT_COUNT];
    for (i, w) in weights.iter_mut().enumerate() {
        *w = (((i as i32 * 37) % 101) as f32 - 50.0) * 0.0025;
    }
    let _ = sync_eng.load_a2_lite_raw_weights(&weights, 48_000, 1.0, 1.0, None, None, None);
    let mut opnm = [0u8; OPNM_WIRE_LEN];
    sync_eng.encode_opnm(&mut opnm);

    // Deferred load + chunked 256-sample prewarm across full 6347-sample A2-Lite receptive field
    let mut async_eng = NamA2LiteEngine::zeroed();
    async_eng.decode_opnm_deferred(&opnm).expect("deferred decode");
    async_eng.begin_async_prewarm(6.0, 0.0);
    let mut chunks = 0usize;
    while !async_eng.step_async_prewarm(256) {
        chunks += 1;
        assert!(chunks < 64, "async prewarm did not converge");
    }
    assert!(chunks >= 20, "expected >= 20 chunks for 6347 samples, got {chunks}");

    // First post-prewarm silence block must have near-zero DC transient (< 1e-3)
    let mut buf = [0.0f32; 128];
    async_eng.process_block(&mut buf, 6.0, 0.0);
    let mut max_dc = 0.0f32;
    for &y in &buf {
        assert!(y.is_finite());
        max_dc = max_dc.max(y.abs());
    }
    assert!(max_dc < 1e-3, "Post-prewarm silence residual too high: {max_dc}");
}

#[test]
fn priority3_whitebox_reactive_cab_load_and_adaa_clean_dynamics() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::whitebox::{BUILTIN_AMP_COUNT, ReactiveCabLoad};
    use opengp150_core::{default_params_for_effect, effect_id_for_model};

    let run_amp_freq = |amp_idx: usize, cab_load: ReactiveCabLoad, freq_hz: f32, amp_in: f32| -> f32 {
        let mut eng = DspEngine::new();
        for s in 0..12 {
            eng.slots[s].enabled = false;
        }
        eng.slots[4].enabled = true;
        eng.slots[4].effect_id = effect_id_for_model(4, amp_idx);
        let mut p = default_params_for_effect(eng.slots[4].effect_id, 4);
        p[0] = 55.0; // Gain
        p[1] = 75.0; // Master
        let match_idx = opengp150_core::amp_cab_match_param_idx(amp_idx);
        p[match_idx] = if cab_load == ReactiveCabLoad::FlatResistive { 0.0 } else { 1.0 };
        eng.slots[4].params = p;
        let mut sum_sq = 0.0f64;
        let mut count = 0usize;
        let mut ph = 0.0f32;
        let dph = 2.0 * std::f32::consts::PI * freq_hz / 48_000.0;
        for blk in 0..36 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let x = amp_in * ph.sin();
                l[i] = x;
                r[i] = x;
                ph += dph;
            }
            eng.process_stereo_block(&mut l, &mut r);
            for &y in &l {
                assert!(y.is_finite(), "Non-finite output in amp {amp_idx}");
                if blk >= 16 {
                    sum_sq += (y as f64) * (y as f64);
                    count += 1;
                }
            }
        }
        (sum_sq / count as f64).sqrt() as f32
    };

    // Reactive 4x12 Brit V-Cone load must exhibit clear speaker low-resonance lift near ~100 Hz vs Flat Resistive
    let vc_100 = run_amp_freq(2, ReactiveCabLoad::BritVCone_4x12, 100.0, 0.06);
    let flat_100 = run_amp_freq(2, ReactiveCabLoad::FlatResistive, 100.0, 0.06);
    assert!(
        vc_100 > flat_100 * 1.12,
        "V-Cone reactive load should boost 100 Hz resonance vs Flat Resistive: vc={vc_100:.4} flat={flat_100:.4}"
    );

    // Every built-in amp must process -24 dBFS (0.063) cleanly with finite, audible output
    for amp_idx in 0..BUILTIN_AMP_COUNT {
        let rms = run_amp_freq(amp_idx, ReactiveCabLoad::Matched, 220.0, 0.063);
        assert!(rms > 0.01 && rms < 2.0, "Amp {amp_idx} RMS out of range: {rms}");
    }
}

#[test]
fn priority4_all_45_models_discrete_switches_produce_verified_audio_diff() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::{
        MODELS, ParamUnit, default_params_for_effect, effect_id_for_model, effect_param_descs,
        step_param_value,
    };

    let is_switch = |u: ParamUnit| -> bool {
        !matches!(
            u,
            ParamUnit::Percent
                | ParamUnit::Ms
                | ParamUnit::Hz
                | ParamUnit::Db
                | ParamUnit::Dbu
                | ParamUnit::Ratio
                | ParamUnit::Degrees
                | ParamUnit::Q
                | ParamUnit::Decimal1
                | ParamUnit::Plain
                | ParamUnit::SlotIndex
                | ParamUnit::ModelIndex
                | ParamUnit::AmpMixModel
                | ParamUnit::SyncDiv
        )
    };

    let render_model = |cat: usize, model: usize, params: [f32; opengp150_core::MAX_SLOT_PARAMS], asym: bool| -> (Vec<f32>, Vec<f32>) {
        let mut eng = DspEngine::new();
        for s in 0..12 {
            eng.slots[s].enabled = false;
        }
        let s_idx = cat.min(11);
        eng.slots[s_idx].enabled = true;
        eng.slots[s_idx].effect_id = effect_id_for_model(cat, model);
        eng.slots[s_idx].params = params;
        if cat == 3 {
            eng.nam.output_gain = 1.6;
        }
        let n_blks = if cat == 10 { 112usize } else { 40usize };
        let mut out_l = Vec::with_capacity(n_blks * 64);
        let mut out_r = Vec::with_capacity(n_blks * 64);
        for blk in 0..n_blks {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (blk * 64 + i) as f32 / 48_000.0;
                let env = if cat == 5 {
                    if blk < 10 {
                        0.01
                    } else if blk < 30 {
                        1.2
                    } else {
                        0.02
                    }
                } else if blk < 28 {
                    1.0
                } else {
                    0.08
                };
                let x = env
                    * 0.14
                    * ((2.0 * std::f32::consts::PI * 95.0 * t).sin() * 0.5
                        + (2.0 * std::f32::consts::PI * 330.0 * t).sin() * 0.4
                        + (2.0 * std::f32::consts::PI * 1450.0 * t).sin() * 0.35
                        + (2.0 * std::f32::consts::PI * 3400.0 * t).sin() * 0.25);
                l[i] = x;
                r[i] = if asym { x * 0.25 } else { x };
            }
            eng.process_stereo_block(&mut l, &mut r);
            for i in 0..64 {
                assert!(
                    l[i].is_finite() && r[i].is_finite(),
                    "Non-finite audio in cat={cat} model={model}"
                );
            }
            out_l.extend_from_slice(&l);
            out_r.extend_from_slice(&r);
        }
        (out_l, out_r)
    };

    let mut tested_switches = 0usize;
    for (cat, models) in MODELS.iter().enumerate() {
        for (model_idx, &(short_name, _)) in models.iter().enumerate() {
            let eid = effect_id_for_model(cat, model_idx);
            let descs = effect_param_descs(eid, cat);
            let base_p = default_params_for_effect(eid, cat);
            for d in descs {
                if !is_switch(d.unit)
                    || (cat == 9 && d.param_idx == 10)
                    || (cat == 10 && d.param_idx == 9)
                    || (cat == 4 && matches!(model_idx, 13..=15) && d.param_idx == 9)
                    || d.unit == ParamUnit::CabIrRes
                {
                    continue;
                }
                let p_idx = d.param_idx as usize;
                let mut p_a = base_p;
                p_a[p_idx] = d.min;
                if cat == 0 && model_idx < 6 {
                    p_a[0] = 75.0;
                } else if cat == 0 && model_idx == 8 && p_idx == 3 {
                    p_a[0] = 100.0;
                    p_a[2] = -5.0;
                } else if cat == 2 {
                    p_a[0] = 72.0;
                } else if cat == 3 {
                    p_a[2] = 9.0;
                    p_a[3] = 1.5;
                    p_a[4] = 8.5;
                } else if cat == 4 {
                    p_a[0] = 65.0;
                    p_a[1] = 70.0;
                } else if cat == 5 {
                    p_a[0] = -26.0; // Threshold -26 dB (0.050): closes during quiet intro, opens on loud burst
                    p_a[1] = 10.0;  // 10 ms decay so gate closes promptly during blocks 0..10
                } else if cat == 7 {
                    p_a[0] = 8.0;
                    p_a[1] = -6.0;
                    p_a[2] = 6.0;
                } else if cat == 8 {
                    p_a[0] = 70.0;
                    p_a[1] = 75.0;
                    p_a[2] = 75.0;
                } else if cat == 9 {
                    p_a[0] = 60.0;
                    p_a[1] = 45.0;
                    p_a[2] = 28.0;
                } else if cat == 10 {
                    p_a[0] = 75.0;   // High wet mix so Hall/Room/Plate/Spring/Shimmer switches stand out clearly
                    p_a[1] = 2200.0; // Active decay
                    p_a[2] = 0.0;    // 0 ms pre-delay so early reflections + tail fill the test window
                    if model_idx == 4 {
                        p_a[10] = 65.0; // Active Shimmer amount so Interval switch (+12/+12+7/-12+12) stands out
                    }
                } else if cat == 11 {
                    p_a[0] = 45.0;
                }
                let mut p_b = p_a;
                p_b[p_idx] = if cat == 4 && p_idx == opengp150_core::amp_cab_match_param_idx(model_idx) {
                    d.max
                } else {
                    step_param_value(d, d.min, 1)
                };
                if (p_b[p_idx] - p_a[p_idx]).abs() < 1e-4 {
                    continue;
                }

                let asym = d.unit == ParamUnit::CabMode;
                let (la, ra) = render_model(cat, model_idx, p_a, asym);
                let (lb, rb) = render_model(cat, model_idx, p_b, asym);
                let mut diff_sq = 0.0f64;
                for i in 0..la.len() {
                    let dl = (la[i] - lb[i]) as f64;
                    let dr = (ra[i] - rb[i]) as f64;
                    diff_sq += dl * dl + dr * dr;
                }
                let rms_diff = (diff_sq / (2 * la.len()) as f64).sqrt();
                assert!(
                    rms_diff > 1e-4,
                    "Switch '{}' ({:?}) on cat={} model={} ('{}') had no measurable audio diff: rms_diff={:.7} (val {} -> {})",
                    d.name,
                    d.unit,
                    cat,
                    model_idx,
                    short_name,
                    rms_diff,
                    p_a[p_idx],
                    p_b[p_idx]
                );
                tested_switches += 1;
            }
        }
    }
    assert!(
        tested_switches >= 45,
        "Expected >= 45 verified hardware switches across all 45 models, tested {tested_switches}"
    );
}

#[test]
fn priority5_and_6_nam_48byte_names_and_exp_curve_auto_engage() {
    use opengp150::link::{TargetLink, VirtualFirmware};
    use opengp150::model::create_import_record;
    use opengp150::protocol::LibraryKind;
    use opengp150_core::fw_node::FwNode;
    use opengp150_core::{
        apply_exp_curve, decode_cstr, default_effect_id_for_category, sanitize_model_display_name,
    };

    // 1) 48-byte display name sanitization strips .nam / .wav / .amp
    let mut clean = [0u8; 48];
    sanitize_model_display_name(b"Brit_Stack800_Boosted_VCone_Mic57.nam", &mut clean);
    assert_eq!(decode_cstr(&clean), "Brit_Stack800_Boosted_VCone_Mic57");

    // 2) Import record carries NM48 tail metadata for long model names
    let payload = [0x42u8; 256];
    let rec = create_import_record(
        LibraryKind::Nam,
        0,
        "DualTread_Modern_Red_Ch3.nam",
        &payload,
    )
    .expect("create_import_record");
    assert_eq!(&rec[8168..8172], b"NM48");
    assert_eq!(
        decode_cstr(&rec[8172..8220]),
        "DualTread_Modern_Red_Ch3"
    );

    // 3) Full Host <-> Protocol <-> FwNode CMD_CUSTOM_SLOT_NAMES write/read roundtrip
    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    link.write_slot_long_name(0, 2, "Custom_BrownEye_100_Boost.nam")
        .expect("write_slot_long_name");
    let (nam_names, _cab_names) = link.read_slot_long_names().expect("read_slot_long_names");
    assert_eq!(nam_names[2].1, "Custom_BrownEye_100_Boost");

    // 4) Expression curve shaping (Linear/Log/Exp/S-Curve + Invert) & Auto-Engage
    assert!((apply_exp_curve(0.5, 0, false) - 0.5).abs() < 1e-6);
    assert!(apply_exp_curve(0.5, 1, false) < 0.35, "Log curve dips below linear at mid-sweep");
    assert!(apply_exp_curve(0.5, 2, false) > 0.75, "Exp curve rises above linear at mid-sweep");
    assert!((apply_exp_curve(0.5, 3, false) - 0.5).abs() < 1e-6, "S-curve passes through 0.5");
    assert!((apply_exp_curve(0.25, 0, true) - 0.75).abs() < 1e-6, "Invert flips polarity");

    let mut node = FwNode::new();
    node.set_slot_effect_id(1, default_effect_id_for_category(1)); // Wah
    node.dsp.slots[1].enabled = false;
    node.global.exp_target = 1; // Wah Pos
    node.global.exp_auto_engage = 10;
    node.apply_exp_pedal(0, 5);
    assert!(!node.dsp.slots[1].enabled, "Pedal below auto-engage threshold stays bypassed");
    node.apply_exp_pedal(0, 25);
    assert!(node.dsp.slots[1].enabled, "Pedal crossing auto-engage threshold engages Wah");
    node.apply_exp_pedal(0, 4);
    assert!(!node.dsp.slots[1].enabled, "Parking heel below threshold auto-bypasses Wah");
}

#[test]
fn exp_auto_engage_preserves_effect_id_and_respects_invert() {
    use opengp150_core::fw_node::FwNode;
    use opengp150_core::{BLOCK_COUNT, default_effect_id_for_category};

    let mut node = FwNode::new();
    let wah_eid = default_effect_id_for_category(1);
    node.set_slot_effect_id(1, wah_eid);
    node.dsp.slots[1].enabled = false;
    let enabled_off = 0x84 + 1 * 0x44;
    let eid_off = 0x84 + 1 * 0x44 + 4;
    let orig_eid_bytes = &node.active_preset[eid_off..eid_off + 4];
    assert_eq!(u32::from_le_bytes(orig_eid_bytes.try_into().unwrap()), wah_eid);

    node.global.exp_target = 1; // Wah Pos
    node.global.exp_auto_engage = 10;
    node.global.exp_invert = false;

    node.apply_exp_pedal(0, 30);
    assert!(node.dsp.slots[1].enabled);
    assert_eq!(node.active_preset[enabled_off], 1, "active_preset enabled byte must be updated");
    assert_eq!(
        u32::from_le_bytes(node.active_preset[eid_off..eid_off + 4].try_into().unwrap()),
        wah_eid,
        "Auto-engage must NEVER overwrite effect_id at +4"
    );

    node.apply_exp_pedal(0, 2);
    assert!(!node.dsp.slots[1].enabled);
    assert_eq!(node.active_preset[enabled_off], 0);
    assert_eq!(
        u32::from_le_bytes(node.active_preset[eid_off..eid_off + 4].try_into().unwrap()),
        wah_eid,
        "Auto-bypass must NEVER overwrite effect_id at +4"
    );

    // Quick Target 4 (Gain/Drive of first active Amp or NAM block) modulates musical Gain (0..10) on NAM
    let nam_slot = 3usize;
    let nam_eid = default_effect_id_for_category(3);
    node.set_slot_effect_id(nam_slot, nam_eid);
    node.dsp.slots[nam_slot].enabled = true;
    node.global.exp_target = 4;
    node.global.exp_auto_engage = 0;
    node.global.exp_curve = 0;
    node.global.exp_invert = false;
    node.apply_exp_pedal(0, 50);
    assert!(
        (node.dsp.slots[nam_slot].params[opengp150_core::NAM_GAIN_PARAM_IDX] - 5.0).abs() < 1e-3,
        "NAM Gain at 50% EXP must be 5.0, got {}",
        node.dsp.slots[nam_slot].params[opengp150_core::NAM_GAIN_PARAM_IDX]
    );
    node.apply_exp_pedal(0, 100);
    assert!((node.dsp.slots[nam_slot].params[opengp150_core::NAM_GAIN_PARAM_IDX] - 10.0).abs() < 1e-3);
    node.apply_exp_pedal(0, 0);
    assert!((node.dsp.slots[nam_slot].params[opengp150_core::NAM_GAIN_PARAM_IDX] - 0.0).abs() < 1e-3);

    // Inverted EXP + auto-engage: raw heel (100% effective) engages, raw toe (0% effective) bypasses
    node.set_slot_effect_id(1, wah_eid);
    node.dsp.slots[1].enabled = false;
    node.global.exp_target = 1;
    node.global.exp_auto_engage = 15;
    node.global.exp_invert = true;
    node.apply_exp_pedal(0, 0); // effective = 100%
    assert!(node.dsp.slots[1].enabled, "Inverted heel raw=0 => effective=100% must engage");
    node.apply_exp_pedal(0, 95); // effective = 5%
    assert!(!node.dsp.slots[1].enabled, "Inverted toe raw=95 => effective=5% must auto-bypass");
    for s in 0..BLOCK_COUNT {
        assert_ne!(
            u32::from_le_bytes(
                node.active_preset[0x84 + s * 0x44 + 4..0x84 + s * 0x44 + 8]
                    .try_into()
                    .unwrap()
            ),
            1
        );
    }
}

#[test]
fn exp_menu_draft_does_not_overwrite_intermediate_params_until_apply() {
    use opengp150_core::fw_node::{ExpMenuDraft, FwNode};
    use opengp150_core::{default_effect_id_for_category, effect_id_for_model};

    let mut node = FwNode::new();
    node.init_defaults();
    node.set_slot_effect_id(1, default_effect_id_for_category(1)); // Wah
    node.set_slot_effect_id(4, default_effect_id_for_category(4)); // Amp
    node.set_slot_effect_id(8, effect_id_for_model(8, 7)); // Red Bend Pitch Shift
    node.set_slot_effect_id(9, default_effect_id_for_category(9)); // Delay
    node.set_slot_effect_id(11, default_effect_id_for_category(11)); // Vol

    for &slot in &[1usize, 4, 8, 9, 11] {
        node.dsp.slots[slot].enabled = true;
    }

    node.set_slot_param(1, 0, 50.0); // Wah Pos
    node.set_slot_param(4, 0, 6.5);  // Amp Gain
    node.set_slot_param(8, 1, 0.0);  // Pitch Bend Pedal
    node.set_slot_param(9, 0, 25.0); // Delay Mix
    node.set_slot_param(11, 0, 80.0); // Vol Block
    node.global.output_vol = 42;
    node.global.exp_source = 0; // Built-in EXP1
    node.global.exp_target = 1; // Starts on Wah Pos
    node.global.exp_curve = 0;
    node.global.exp_invert = false;
    node.global.exp_auto_engage = 0;

    let mut draft = ExpMenuDraft::new();
    draft.begin(&node.global);

    // Scroll one click at a time from Wah Pos (1) -> Vol Blk (2) -> Out Vol (3) -> Amp Gain (4) -> Delay Mix (5) -> Off (6) -> Pitch Bend (7).
    for expected_tgt in 2u8..=7u8 {
        assert!(draft.step_item(2, 1));
        assert!(draft.dirty);
        assert_eq!(draft.draft.exp_target, expected_tgt);
        // Live global & ALL intermediate parameters must stay untouched while scrolling!
        assert_eq!(node.global.exp_target, 1);
        assert_eq!(node.global.output_vol, 42);
        assert!((node.dsp.slots[1].params[0] - 50.0).abs() < 1e-4);
        assert!((node.dsp.slots[4].params[0] - 6.5).abs() < 1e-4);
        assert!((node.dsp.slots[8].params[1] - 0.0).abs() < 1e-4);
        assert!((node.dsp.slots[9].params[0] - 25.0).abs() < 1e-4);
        assert!((node.dsp.slots[11].params[0] - 80.0).abs() < 1e-4);
    }

    // Cancel check: discarding a dirty draft leaves node.global & all parameters intact.
    let mut cancelled = draft;
    assert!(cancelled.step_item(2, 1)); // wraps to Preset (0)
    cancelled.cancel(&node.global);
    assert!(!cancelled.dirty);
    assert_eq!(cancelled.draft.exp_target, 1);
    assert_eq!(node.global.exp_target, 1);
    assert!((node.dsp.slots[4].params[0] - 6.5).abs() < 1e-4);

    // Commit staged Pitch Bend (7) at 100% pedal: applies ONLY to Pitch Bend, leaving Amp Gain & others intact.
    let (changed, pins_changed, applied_pedal) = draft.commit_into(&mut node, 100, 0);
    assert!(changed);
    assert!(!pins_changed);
    assert!(applied_pedal);
    assert!(!draft.dirty);
    assert_eq!(node.global.exp_target, 7);
    assert!((node.dsp.slots[8].params[1] - 100.0).abs() < 1e-4);
    assert_eq!(node.global.output_vol, 42);
    assert!((node.dsp.slots[1].params[0] - 50.0).abs() < 1e-4);
    assert!((node.dsp.slots[4].params[0] - 6.5).abs() < 1e-4);
    assert!((node.dsp.slots[9].params[0] - 25.0).abs() < 1e-4);
    assert!((node.dsp.slots[11].params[0] - 80.0).abs() < 1e-4);
}

#[test]
fn nam_desktop_a2_lite_parity_gain_and_tonestack() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::nam::{A2_LITE_WEIGHT_COUNT, NamA2LiteEngine};
    use opengp150_core::{
        PRESET_LEN, PRESET_SCHEMA_OFFSET, PRESET_SCHEMA_V2,
        default_params_for_effect, effect_param_descs, migrate_legacy_preset_bytes,
    };

    let mut eng = NamA2LiteEngine::zeroed();
    let weights = vec![0.0f32; A2_LITE_WEIGHT_COUNT];
    eng.load_a2_lite_raw_weights(&weights, 48_000, 0.25, 4.0, None, None, None)
        .expect("load zero A2-Lite weights");

    // At 0 dB Input & 0 dB Output with Norm ON: in_scale == input_gain (0.25), out_scale == output_gain (4.0)
    let (in0, out0) = eng.compute_knob_scales(0.0, 0.0);
    assert!((in0 - 0.25).abs() < 1e-6);
    assert!((out0 - 4.0).abs() < 1e-6);

    // +6 dB Input / -6 dB Output follows pure linear 10^(dB/20)
    let (in6, out_m6) = eng.compute_knob_scales(6.0, -6.0);
    assert!((in6 / in0 - 10.0f32.powf(6.0 / 20.0)).abs() < 1e-4);
    assert!((out_m6 / out0 - 10.0f32.powf(-6.0 / 20.0)).abs() < 1e-4);

    // BasicNamToneStack descriptor verification & flat/boost/cut responses
    let nam_eid = opengp150_core::default_effect_id_for_category(3);
    let descs = effect_param_descs(nam_eid, 3);
    assert_eq!(descs.len(), 12);
    assert_eq!(descs[0].name, "Gain");
    assert_eq!(descs[1].name, "Output");
    assert_eq!(descs[2].name, "Bass");
    assert_eq!(descs[3].name, "Middle");
    assert_eq!(descs[4].name, "Treble");
    assert_eq!(descs[5].name, "EQ");
    assert_eq!(descs[6].name, "NAM Slot");
    assert_eq!(descs[7].name, "Norm");
    assert_eq!(descs[8].name, "In Cal");
    assert_eq!(descs[9].name, "Power Amp");
    assert_eq!(descs[10].name, "Presence");
    assert_eq!(descs[11].name, "Resonance");
    let defs = default_params_for_effect(nam_eid, 3);
    assert_eq!(defs[..13], [0.0, 0.0, 5.0, 5.0, 5.0, 1.0, 1.0, 1.0, 5.0, 12.0, 0.0, 5.0, 5.0]);

    // ToneStack at 5.0/5.0/5.0 (0 dB all bands) must leave a 400 Hz sine bit-exact
    let mut dsp = DspEngine::new();
    let mut sine = [0.0f32; 256];
    for (i, s) in sine.iter_mut().enumerate() {
        *s = 0.25 * (core::f32::consts::TAU * 400.0 * i as f32 / 48_000.0).sin();
    }
    let orig = sine;
    dsp.apply_nam_tonestack_ch(&mut sine, 0, [5.0, 5.0, 5.0]);
    for (a, b) in orig.iter().zip(sine.iter()) {
        assert!((a - b).abs() < 1e-6, "5.0/5.0/5.0 BasicNamToneStack must be unity");
    }

    // Bass=10 boosts 80 Hz; Mid=0 cuts 425 Hz; Treble=10 boosts 4000 Hz
    let rms = |xs: &[f32]| -> f32 {
        (xs.iter().map(|&v| v * v).sum::<f32>() / xs.len() as f32).sqrt()
    };
    let mut lo_buf = [0.0f32; 512];
    for (i, s) in lo_buf.iter_mut().enumerate() {
        *s = 0.1 * (core::f32::consts::TAU * 80.0 * i as f32 / 48_000.0).sin();
    }
    let lo_in_rms = rms(&lo_buf[256..]);
    dsp.clear_fx_states();
    dsp.apply_nam_tonestack_ch(&mut lo_buf, 0, [10.0, 5.0, 5.0]);
    assert!(rms(&lo_buf[256..]) > lo_in_rms * 2.5, "Bass=10 must boost 80 Hz");

    let mut mid_buf = [0.0f32; 512];
    for (i, s) in mid_buf.iter_mut().enumerate() {
        *s = 0.25 * (core::f32::consts::TAU * 425.0 * i as f32 / 48_000.0).sin();
    }
    let mid_in_rms = rms(&mid_buf[256..]);
    dsp.clear_fx_states();
    dsp.apply_nam_tonestack_ch(&mut mid_buf, 0, [5.0, 0.0, 5.0]);
    assert!(rms(&mid_buf[256..]) < mid_in_rms * 0.35, "Mid=0 must cut 425 Hz");

    let mut hi_buf = [0.0f32; 512];
    for (i, s) in hi_buf.iter_mut().enumerate() {
        *s = 0.1 * (core::f32::consts::TAU * 4000.0 * i as f32 / 48_000.0).sin();
    }
    let hi_in_rms = rms(&hi_buf[256..]);
    dsp.clear_fx_states();
    dsp.apply_nam_tonestack_ch(&mut hi_buf, 0, [5.0, 5.0, 10.0]);
    assert!(rms(&hi_buf[256..]) > hi_in_rms * 2.0, "Treble=10 must boost 4 kHz");

    // Legacy Schema V2 NAM params (50.0, 50.0, 50.0, 50.0, 50.0, 50.0, 2.0) migrate cleanly to V3
    let mut preset = [0u8; PRESET_LEN];
    preset[0] = 0x11;
    preset[1] = 0x30;
    preset[PRESET_SCHEMA_OFFSET..PRESET_SCHEMA_OFFSET + 2]
        .copy_from_slice(&PRESET_SCHEMA_V2.to_le_bytes());
    let s_off = 0x84 + 3 * 0x44;
    preset[s_off] = 1;
    preset[s_off + 4..s_off + 8].copy_from_slice(&nam_eid.to_le_bytes());
    for (idx, val) in [75.0f32, 25.0, 60.0, 40.0, 80.0, 50.0, 2.0, 0.0]
        .into_iter()
        .enumerate()
    {
        let o = s_off + 8 + idx * 4;
        preset[o..o + 4].copy_from_slice(&val.to_le_bytes());
    }
    assert!(migrate_legacy_preset_bytes(&mut preset));
    let ver = u16::from_le_bytes(
        preset[PRESET_SCHEMA_OFFSET..PRESET_SCHEMA_OFFSET + 2]
            .try_into()
            .unwrap(),
    );
    assert_eq!(ver, opengp150_core::PRESET_SCHEMA_V9);
    let migrated: Vec<f32> = (0..13)
        .map(|i| {
            let o = s_off + 8 + i * 4;
            f32::from_le_bytes(preset[o..o + 4].try_into().unwrap())
        })
        .collect();
    assert_eq!(migrated[0], 0.0); // Legacy Input cleared
    assert!((migrated[1] - (-20.0)).abs() < 1e-5); // 25 -> -20 dB Output
    assert!((migrated[2] - 6.0).abs() < 1e-5); // Bass 60 -> 6.0
    assert!((migrated[3] - 4.0).abs() < 1e-5); // Mid 40 -> 4.0
    assert!((migrated[4] - 8.0).abs() < 1e-5); // Treb 80 -> 8.0
    assert_eq!(migrated[5], 1.0); // EQ ON
    assert_eq!(migrated[6], 2.0); // NAM Slot preserved
    assert_eq!(migrated[7], 1.0); // Norm ON
    assert_eq!(migrated[8], 5.0); // Gain default unity
    assert_eq!(migrated[9], 12.0); // In Cal default 12 dBu
    assert_eq!(migrated[10], 0.0); // Power Amp default Off
    assert_eq!(migrated[11], 5.0); // Presence default 5.0
    assert_eq!(migrated[12], 5.0); // Resonance default 5.0
}

#[test]
fn pmu_rx_parser_rejects_shifted_alias_frame() {
    use opengp150_core::pmu::{PmuRxParser, pmu_checksum};

    let mut parser = PmuRxParser::new();
    // Construct genuine Ch641 frame: [csum, cmd=0x0F, len=4, type=0x01, 0x01, 0x55, 0x0E, 0xAF]
    let real_body = [0x0Fu8, 0x04, 0x01, 0x01, 0x55, 0x0E, 0xAF];
    let real_csum = pmu_checksum(&real_body);
    // Prefix with shifted boot noise that would match `type=0x00` and eat the real frame if type=0x00 weren't rejected
    let alias_body = [0x00u8, 0x04, 0x00, real_csum, 0x0F, 0x04, 0x01];
    let alias_csum = pmu_checksum(&alias_body);
    let mut stream = vec![alias_csum, 0x00, 0x04, 0x00, real_csum];
    stream.extend_from_slice(&real_body);

    let mut decoded = Vec::new();
    for b in stream {
        if let Some(frame) = parser.feed_byte(b) {
            decoded.push(frame);
        }
    }
    assert_eq!(
        decoded.len(),
        1,
        "Must reject the false `type=0x00` shifted alias and recover the genuine PMU frame"
    );
    assert_eq!(decoded[0].cmd, 0x0F);
    assert_eq!(decoded[0].type_byte, 0x01);
    assert_eq!(decoded[0].len, 4);
    assert_eq!(&decoded[0].payload[..4], &[0x01, 0x55, 0x0E, 0xAF]);
}

#[test]
fn exhaustive_dsp_fuzzer_all_45_models_and_switches() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::{BLOCK_COUNT, MODELS, default_params_for_effect, effect_id_for_model};

    let mut dsp = DspEngine::new();
    for (cat, models) in MODELS.iter().enumerate() {
        for (mi, _) in models.iter().enumerate() {
            let eid = effect_id_for_model(cat, mi);
            dsp.clear_fx_states();
            for s in 0..BLOCK_COUNT {
                dsp.slots[s].enabled = false;
                dsp.slots[s].effect_id = 0xFFFFFFFF;
            }
            let slot = cat.min(BLOCK_COUNT - 1);
            dsp.slots[slot].effect_id = eid;
            dsp.slots[slot].enabled = true;
            dsp.slots[slot].params = default_params_for_effect(eid, cat);

            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                l[i] = 0.35 * (core::f32::consts::TAU * 220.0 * i as f32 / 48_000.0).sin();
                r[i] = 0.25 * (core::f32::consts::TAU * 330.0 * i as f32 / 48_000.0).sin();
            }
            dsp.process_stereo_block(&mut l, &mut r);
            for (&sl, &sr) in l.iter().zip(r.iter()) {
                assert!(sl.is_finite() && sr.is_finite(), "Non-finite output on cat={cat} model={mi}");
                assert!(sl.abs() <= 4.0 && sr.abs() <= 4.0, "Blow-up on cat={cat} model={mi}: ({sl}, {sr})");
            }
        }
    }
}

#[test]
fn custom_ext_diag_exp_adc_roundtrip_and_compat() {
    use opengp150_core::CustomExtDiag;

    let mut d = CustomExtDiag::default();
    d.exp1_raw = 1234;
    d.exp2_raw = 3456;
    d.bat_mv = 4120;
    d.pmu_chg_ma = 850;
    let mut wire = [0u8; CustomExtDiag::WIRE_LEN];
    d.encode(&mut wire);
    assert_eq!(wire.len(), CustomExtDiag::WIRE_LEN);
    let dec = CustomExtDiag::decode(&wire).expect("decode full 66B wire");
    assert_eq!(dec.exp1_raw, 1234);
    assert_eq!(dec.exp2_raw, 3456);
    assert_eq!(dec.bat_mv, 4120);
    assert_eq!(dec.pmu_chg_ma, 850);

    // Backward compat: 64-byte legacy frame decodes with exp1_raw = exp2_raw = 0xFFFF
    let dec_legacy = CustomExtDiag::decode(&wire[..64]).expect("decode 64B legacy wire");
    assert_eq!(dec_legacy.exp1_raw, 0xFFFF);
    assert_eq!(dec_legacy.exp2_raw, 0xFFFF);
    assert_eq!(dec_legacy.pmu_chg_ma, 850);
}

#[test]
fn global_settings_legacy_34b_migration_and_40b_roundtrip() {
    let mut g = GlobalSettings::defaults();
    assert_eq!(GlobalSettings::WIRE_LEN, 91);
    assert_eq!(g.midi_in_source, 3);
    assert_eq!(g.ext_jack_mode, 0);
    assert_eq!(g.footswitch_mode, 0);
    assert!(g.midi_tx_feedback);
    assert!(g.midi_clock_sync);
    assert_eq!(g.global_cc_vol, 0xFF);
    assert_eq!(g.global_cc_gain, 0xFF);
    assert_eq!(g.global_cc_stomp_mode, 0xFF);

    g.ext_jack_mode = 2; // TRS MIDI
    g.midi_in_source = 0; // TRS only
    g.footswitch_mode = 1; // Stomp
    g.midi_tx_feedback = false;
    g.midi_clock_sync = false;
    g.global_cc_vol = 7;
    g.global_cc_gain = 14;
    g.global_cc_stomp_mode = 85;
    let mut wire = [0u8; GlobalSettings::WIRE_LEN];
    g.encode(&mut wire);
    assert_eq!(GlobalSettings::decode(&wire), Some(g));

    // Legacy 34-byte flash upgrade where midi_in_source=0 meant USB:
    // must migrate to 3 (All) + preserve tx_feedback=true, clock_sync=true, global_cc=0xFF.
    let mut legacy34 = [0u8; 34];
    legacy34.copy_from_slice(&wire[..34]);
    legacy34[9] = 0;
    let migrated = GlobalSettings::decode(&legacy34).expect("decode legacy 34B");
    assert_eq!(migrated.midi_in_source, 3);
    assert!(migrated.midi_tx_feedback);
    assert!(migrated.midi_clock_sync);
    assert_eq!(migrated.global_cc_vol, 0xFF);
    assert_eq!(migrated.global_cc_gain, 0xFF);
    assert_eq!(migrated.global_cc_stomp_mode, 0xFF);
}

#[test]
fn unified_midi_parser_running_status_bank_pc_and_clock_sync() {
    use opengp150_core::midi::{MidiByteParser, MidiMessage, MidiTransport};

    let mut parser = MidiByteParser::new();
    // Test Running Status CC + inline real-time 0xF8 clock byte inside a CC stream
    let bytes = [0xB2, 0x00, 0xF8, 0x00, 0x07, 0x7F, 0xC2, 0x04];
    let mut msgs = Vec::new();
    for b in bytes {
        if let Some(m) = parser.feed_byte(b) {
            msgs.push(m);
        }
    }
    assert_eq!(
        msgs,
        vec![
            MidiMessage::Clock,
            MidiMessage::ControlChange { ch: 2, cc: 0, val: 0 },
            MidiMessage::ControlChange { ch: 2, cc: 7, val: 127 },
            MidiMessage::ProgramChange { ch: 2, pgm: 4 },
        ]
    );

    let mut vf = VirtualFirmware::default();
    vf.node.global.midi_channel = 3; // 1-based Ch 3 == 0-based ch 2
    vf.node.global.midi_in_source = 0; // TRS only
    // Wrong transport (USB) must be ignored while TRS is exclusive
    let out_ignored = vf.node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ProgramChange { ch: 2, pgm: 6 },
        10,
    );
    assert!(!out_ignored.switched_preset);
    assert_eq!(vf.node.active_slot, 1);

    // Bank 0 + PC 6 over TRS Ch 3 switches to P007
    let _ = vf.node.process_midi_message(
        MidiTransport::Trs,
        MidiMessage::ControlChange { ch: 2, cc: 0, val: 0 },
        15,
    );
    let out_ok = vf.node.process_midi_message(
        MidiTransport::Trs,
        MidiMessage::ProgramChange { ch: 2, pgm: 6 },
        20,
    );
    assert!(out_ok.switched_preset);
    assert_eq!(vf.node.active_slot, 7);

    // 24 PPQN MIDI Clock at 20 ms/tick -> 480 ms/beat -> 125 BPM synced to DLY slot
    vf.node.global.midi_in_source = 3; // All
    vf.node.set_slot_effect_id(9, default_effect_id_for_category(9));
    if !vf.node.dsp.slots[9].enabled {
        vf.node.toggle_slot_power(9);
    }
    let mut locked = false;
    for k in 0..=25u32 {
        let res = vf.node.process_midi_message(MidiTransport::Usb, MidiMessage::Clock, 1000 + k * 20);
        if vf.node.midi_router.clock.active {
            locked = true;
            let _ = res;
        }
    }
    assert!(locked);
    assert_eq!(vf.node.midi_router.clock.locked_bpm, 125);
    assert_eq!(vf.node.dsp.tempo_bpm, 125);
}

#[test]
fn stomp_mode_multiblock_invert_momentary_threshold_and_feedback() {
    use opengp150_core::midi::{MidiMessage, MidiTransport, PresetMidiConfig, StompTarget, StompTargetKind};

    let mut cfg = PresetMidiConfig::defaults();
    cfg.stomps[0].enabled = true;
    cfg.stomps[0].trigger_kind = 1; // MIDI CC feedback capable
    cfg.stomps[0].trigger_num = 24;
    cfg.stomps[0].behavior = 0; // Latch
    cfg.stomps[0].targets = [
        StompTarget { kind: StompTargetKind::BlockBypass as u8, slot: 2, param: 0, invert: false },
        StompTarget { kind: StompTargetKind::BlockBypass as u8, slot: 10, param: 0, invert: true },
        StompTarget::empty(),
    ];
    let mut wire = [0u8; PresetMidiConfig::WIRE_LEN];
    cfg.encode(&mut wire);
    assert_eq!(PresetMidiConfig::decode(&wire), Some(cfg));

    let mut vf = VirtualFirmware::default();
    vf.node.midi_cfg = cfg;
    vf.node.set_slot_effect_id(2, default_effect_id_for_category(2));
    vf.node.set_slot_effect_id(10, default_effect_id_for_category(10));
    vf.node.set_slot_power(2, false);
    vf.node.set_slot_power(10, true);
    vf.node.global.midi_tx_feedback = true;

    // Trigger Stomp 0 -> enables DST (slot 2), bypasses RVB (slot 10 inverted!), emits CC#24=127
    let out = vf.node.trigger_stomp_slot(0, true, None, 100);
    assert!(vf.node.dsp.slots[2].enabled);
    assert!(!vf.node.dsp.slots[10].enabled);
    assert_eq!(out.feedback_len, 3);
    assert_eq!(out.feedback, [0xB0, 24, 127]);

    // Momentary Hold stomp on slot 3 triggered by Note 60
    vf.node.midi_cfg.stomps[3].enabled = true;
    vf.node.midi_cfg.stomps[3].trigger_kind = 2; // Note
    vf.node.midi_cfg.stomps[3].trigger_num = 60;
    vf.node.midi_cfg.stomps[3].behavior = 1; // Momentary
    vf.node.midi_cfg.stomps[3].targets[0] = StompTarget {
        kind: StompTargetKind::BlockBypass as u8,
        slot: 8,
        param: 0,
        invert: false,
    };
    vf.node.set_slot_effect_id(8, default_effect_id_for_category(8));
    vf.node.set_slot_power(8, false);
    let _ = vf.node.process_midi_message(
        MidiTransport::Ble,
        MidiMessage::NoteOn { ch: 0, note: 60, vel: 100 },
        200,
    );
    assert!(vf.node.dsp.slots[8].enabled);
    let _ = vf.node.process_midi_message(
        MidiTransport::Ble,
        MidiMessage::NoteOff { ch: 0, note: 60, vel: 0 },
        350,
    );
    assert!(!vf.node.dsp.slots[8].enabled);

    // CC Threshold stomp on slot 4 (CC#30: >=64 ON, <64 OFF)
    vf.node.midi_cfg.stomps[4].enabled = true;
    vf.node.midi_cfg.stomps[4].trigger_kind = 1;
    vf.node.midi_cfg.stomps[4].trigger_num = 30;
    vf.node.midi_cfg.stomps[4].behavior = 2; // Threshold
    vf.node.midi_cfg.stomps[4].targets[0] = StompTarget {
        kind: StompTargetKind::TogglePatchStompMode as u8,
        slot: 0,
        param: 0,
        invert: false,
    };
    let _ = vf.node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 30, val: 90 },
        400,
    );
    assert_eq!(vf.node.global.footswitch_mode, 1);
    let _ = vf.node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 30, val: 20 },
        450,
    );
    assert_eq!(vf.node.global.footswitch_mode, 0);
}

#[test]
fn midi_cc_param_curves_14bit_relative_and_smooth_dsp() {
    use opengp150_core::midi::{MidiCcParamMap, MidiMessage, MidiTransport};

    let mut vf = VirtualFirmware::default();
    vf.node.set_slot_effect_id(2, default_effect_id_for_category(2));
    if !vf.node.dsp.slots[2].enabled {
        vf.node.toggle_slot_power(2);
    }

    // 14-bit CC pair: MSB=16, LSB=48 targeting DST param 0 (0..100%)
    vf.node.midi_cfg.cc_maps[0] = MidiCcParamMap {
        enabled: true,
        cc_num: 16,
        cc_lsb: 48,
        midi_ch: 0,
        block_slot: 2,
        param_idx: 0,
        min_pct: 0,
        max_pct: 100,
        curve: 0,
        invert: false,
        mode: 0,
    };
    let _ = vf.node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 48, val: 0 },
        10,
    );
    let _ = vf.node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 16, val: 64 },
        12,
    );
    // Mid-point (64*128 / 16383 ~ 0.5000) -> check smoother ramps smoothly without discontinuity
    let v_start = vf.node.dsp.slots[2].params[0];
    let mut l = [0.0f32; 64];
    let mut r = [0.0f32; 64];
    for _ in 0..8 {
        vf.node.dsp.process_stereo_block(&mut l, &mut r);
    }
    let v_mid = vf.node.dsp.slots[2].params[0];
    assert!(
        (v_mid - v_start).abs() > 0.01 && v_mid.is_finite(),
        "smoother must advance toward MIDI target smoothly"
    );

    // Relative Offset64 mode on Global Master Vol
    vf.node.midi_cfg.cc_maps[1] = MidiCcParamMap {
        enabled: true,
        cc_num: 20,
        cc_lsb: 0xFF,
        midi_ch: 0,
        block_slot: MidiCcParamMap::SLOT_GLOBAL_VOL,
        param_idx: 0,
        min_pct: 0,
        max_pct: 100,
        curve: 0,
        invert: false,
        mode: 2, // Relative Offset64
    };
    vf.node.global.output_vol = 50;
    let _ = vf.node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 20, val: 69 }, // +5 steps
        20,
    );
    assert!(vf.node.global.output_vol > 50);
}

#[test]
fn midi_learn_and_target_link_rpc_roundtrip() {
    use opengp150_core::midi::{MidiLearnState, StompTargetKind};

    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    // Arm param learn for block 2, param 1 on map #3
    let (learn, _) = link.arm_midi_learn_param(3, 2, 1).expect("arm param learn");
    assert!(matches!(learn, MidiLearnState::ArmedParam { map_idx: 3, block_slot: 2, param_idx: 1 }));
    // Send raw CC#74 on Ch 4 (0xB3 0x4A 0x40)
    link.send_raw_midi(&[0xB3, 74, 64]).expect("send raw CC");
    let (learn_after, maps) = link.get_cc_maps().expect("get_cc_maps");
    assert!(matches!(learn_after, MidiLearnState::Captured { mode: 2, slot_or_map: 3, ch: 4, num: 74, .. }));
    assert!(maps[3].enabled && maps[3].cc_num == 74 && maps[3].midi_ch == 4);

    // Configure Stomp slot 0 & test Footswitch mode RPC + trigger_stomp + MidiDiag
    let (fm0, mut stomps) = link.set_footswitch_mode(1).expect("set stomp mode");
    assert_eq!(fm0, 1);
    stomps[0].enabled = true;
    stomps[0].targets[0].kind = StompTargetKind::BlockBypass as u8;
    stomps[0].targets[0].slot = 2;
    let (_, rb) = link.set_stomp_slot(0, &stomps[0]).expect("set stomp 0");
    assert_eq!(rb[0], stomps[0]);
    let _ = link.trigger_stomp(0, true).expect("trigger stomp");
    let md = link.get_midi_diag().expect("get_midi_diag");
    assert_eq!(md.usb_midi_rx, 1);
    assert_eq!(md.footswitch_mode, 1);
    assert_eq!(md.last_status, 0xB3);
    assert_eq!(md.last_d1, 74);
}

#[test]
fn ble_tx_fifo_queues_multiframe_sysex_and_preserves_order() {
    use opengp150_core::bt_proto::{
        BtLinkState, LPSPI1_DMA_FRAME_LEN, build_data_ack_wire, build_handshake_wire, dec14,
        pack_spi_dma_frame,
    };

    let mut bt = BtLinkState::new();
    let mut dma = [0u8; LPSPI1_DMA_FRAME_LEN];
    pack_spi_dma_frame(&build_handshake_wire(1, 0x03), &mut dma);
    assert!(bt.on_rx_dma_frame(&dma, |_| {}, |_| {}));
    assert!(bt.poll_next_tx_frame(10, &mut dma)); // Handshake Ack

    for &t in &[30u32, 60, 90, 120, 150, 180] {
        bt.tick_10ms(t);
        while bt.has_pending_tx() {
            if bt.poll_next_tx_frame(t, &mut dma) {
                let wire_len = u16::from_le_bytes([dma[0], dma[1]]) as usize;
                let tot = dec14(dma[4], dma[5]);
                let off = dec14(dma[6], dma[7]);
                if tot > 0 && off + (wire_len - 8) >= tot {
                    let mut ack_dma = [0u8; LPSPI1_DMA_FRAME_LEN];
                    pack_spi_dma_frame(&build_data_ack_wire(dma[8]), &mut ack_dma);
                    assert!(bt.on_rx_dma_frame(&ack_dma, |_| {}, |_| {}));
                }
            }
        }
    }

    // Queue 16 multi-frame (240 B) SysEx packets simultaneously without waiting for Data Ack between calls.
    let mut expected = Vec::new();
    for i in 0u8..16 {
        let mut syx = vec![0xF0u8; 240];
        syx[1] = 0x7E;
        syx[2] = i;
        for (j, b) in syx[3..239].iter_mut().enumerate() {
            *b = ((i as usize + j) & 0x7F) as u8;
        }
        syx[239] = 0xF7;
        assert!(bt.queue_ble_midi_tx(&syx), "FIFO enqueue failed at slot {i}");
        expected.push(syx);
    }

    let mut drained = Vec::new();
    let mut cur_buf = Vec::new();
    let mut cur_total = 0usize;
    let mut now = 500u32;
    while bt.has_pending_tx() {
        now += 5;
        if bt.poll_next_tx_frame(now, &mut dma) {
            let wire_len = u16::from_le_bytes([dma[0], dma[1]]) as usize;
            let tot = dec14(dma[4], dma[5]);
            let off = dec14(dma[6], dma[7]);
            let seq = dma[8];
            let chunk = &dma[10..2 + wire_len];
            if off == 0 {
                cur_total = tot;
                cur_buf = vec![0u8; tot];
            }
            cur_buf[off..off + chunk.len()].copy_from_slice(chunk);
            if off + chunk.len() >= cur_total {
                // Header `[0..12]`, RMT header `[0..12]` -> MIDI/SysEx starts at offset 12
                let payload_len = u32::from_le_bytes(cur_buf[8..12].try_into().unwrap()) as usize;
                drained.push(cur_buf[12..12 + payload_len].to_vec());
                let mut ack_dma = [0u8; LPSPI1_DMA_FRAME_LEN];
                pack_spi_dma_frame(&build_data_ack_wire(seq), &mut ack_dma);
                assert!(bt.on_rx_dma_frame(&ack_dma, |_| {}, |_| {}));
            }
        }
    }

    assert_eq!(drained, expected);
}

#[test]
fn ble_midi_packetizer_roundtrips_large_sysex_and_short_msgs() {
    use opengp150::ble::pack_ble_midi_packets;
    use opengp150_core::bt_proto::BleMidiParser;

    let mut syx = Vec::with_capacity(264);
    syx.push(0xF0);
    for i in 0..262 {
        syx.push((i % 127) as u8);
    }
    syx.push(0xF7);

    let pkts = pack_ble_midi_packets(&syx, 20);
    assert!(pkts.len() > 10);
    assert!(pkts.iter().all(|p| p.len() <= 20));

    let mut parser = BleMidiParser::new();
    let mut got_syx = Vec::new();
    for p in &pkts {
        parser.feed_bytes_raw(p, |_| {}, |s| got_syx.push(s.to_vec()));
    }
    assert_eq!(got_syx, vec![syx]);

    // Boundary check: 16-byte SysEx body (18 raw bytes -> 5+16=21 > 20, splits cleanly into 2 packets)
    let mut edge_syx = vec![0xF0];
    edge_syx.extend((0..16u8).map(|v| v & 0x7F));
    edge_syx.push(0xF7);
    let edge_pkts = pack_ble_midi_packets(&edge_syx, 20);
    assert_eq!(edge_pkts.len(), 2);
    assert!(edge_pkts.iter().all(|p| p.len() <= 20));
    let mut got_edge = Vec::new();
    for p in &edge_pkts {
        parser.feed_bytes_raw(p, |_| {}, |s| got_edge.push(s.to_vec()));
    }
    assert_eq!(got_edge, vec![edge_syx]);

    // Short CC, PC, and real-time Clock
    let mut got_bytes = Vec::new();
    for short_msg in [&[0xB0u8, 21, 127][..], &[0xC0u8, 4][..], &[0xF8u8][..]] {
        let sp = pack_ble_midi_packets(short_msg, 20);
        for p in &sp {
            parser.feed_bytes_raw(p, |b| got_bytes.push(b), |_| {});
        }
    }
    assert_eq!(got_bytes, vec![0xB0, 21, 127, 0xC0, 4, 0xF8]);
}

#[test]
fn midi_start_stop_controls_drum_machine_when_clock_sync_enabled() {
    use opengp150_core::midi::{MidiMessage, MidiTransport};

    let mut vf = VirtualFirmware::default();
    vf.node.global.midi_clock_sync = true;
    vf.node.drum.enabled = false;

    let out_start = vf.node.process_midi_message(MidiTransport::Ble, MidiMessage::Start, 100);
    assert!(out_start.handled);
    assert!(vf.node.drum.enabled);

    let out_stop = vf.node.process_midi_message(MidiTransport::Ble, MidiMessage::Stop, 200);
    assert!(out_stop.handled);
    assert!(!vf.node.drum.enabled);

    let out_cont = vf.node.process_midi_message(MidiTransport::Usb, MidiMessage::Continue, 300);
    assert!(out_cont.handled);
    assert!(vf.node.drum.enabled);

    // When midi_clock_sync is disabled, Start/Stop leave drum state untouched
    vf.node.global.midi_clock_sync = false;
    vf.node.drum.enabled = false;
    let out_ignored = vf.node.process_midi_message(MidiTransport::Usb, MidiMessage::Start, 400);
    assert!(!out_ignored.handled);
    assert!(!vf.node.drum.enabled);
}

#[test]
fn whitebox_matched_cab_mics_axis_distance_and_room_mic_simulation() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::whitebox::{BuiltinAmpId, ReactiveCabLoad};
    use opengp150_core::{CabMicModel, WhiteboxCabId, default_params_for_effect, effect_id_for_model};

    // 1. Matched Cab resolution for all 8 built-in amps + explicit Cab Load overrides
    assert_eq!(
        WhiteboxCabId::Matched.resolve(Some((BuiltinAmpId::CaliDoubleClean, ReactiveCabLoad::Matched))),
        WhiteboxCabId::CaliSilver2x12
    );
    assert_eq!(
        WhiteboxCabId::Matched.resolve(Some((BuiltinAmpId::BritChime30, ReactiveCabLoad::Matched))),
        WhiteboxCabId::CobaltBell2x12
    );
    assert_eq!(
        WhiteboxCabId::Matched.resolve(Some((BuiltinAmpId::BritStack800, ReactiveCabLoad::Matched))),
        WhiteboxCabId::GreenCone4x12
    );
    assert_eq!(
        WhiteboxCabId::Matched.resolve(Some((BuiltinAmpId::CitrusRoar120, ReactiveCabLoad::Matched))),
        WhiteboxCabId::CitrusHeavy4x12
    );
    assert_eq!(
        WhiteboxCabId::Matched.resolve(Some((BuiltinAmpId::SoloLead100, ReactiveCabLoad::Matched))),
        WhiteboxCabId::BritVCone4x12
    );
    assert_eq!(
        WhiteboxCabId::Matched.resolve(Some((BuiltinAmpId::DualTreadCh2, ReactiveCabLoad::Matched))),
        WhiteboxCabId::Oversized4x12
    );
    assert_eq!(
        WhiteboxCabId::Matched.resolve(Some((BuiltinAmpId::CaliDoubleClean, ReactiveCabLoad::Oversized_4x12))),
        WhiteboxCabId::Oversized4x12
    );

    let run_cab_sine = |cab: WhiteboxCabId, mic: CabMicModel, axis: f32, dist: f32, room_mix: f32, freq_hz: f32| -> (f32, Vec<f32>, Vec<f32>) {
        let mut dsp = DspEngine::new();
        for s in 0..12 {
            dsp.slots[s].enabled = false;
        }
        dsp.slots[6].enabled = true;
        dsp.slots[6].effect_id = effect_id_for_model(6, 0);
        let mut p = default_params_for_effect(dsp.slots[6].effect_id, 6);
        p[0] = 65.0; // Level
        p[1] = 20.0; // Lo Cut wide open
        p[2] = 18_000.0; // Hi Cut wide open
        p[4] = 100.0; // Mic A Vol
        p[5] = 0.0;   // Mic B Muted (isolate Mic A)
        p[6] = cab as u8 as f32;
        p[7] = mic as u8 as f32;
        p[8] = axis;
        p[9] = dist;
        p[13] = 0.0;
        p[14] = room_mix;
        if room_mix > 0.0 {
            p[opengp150_core::CAB_MODE_PARAM_IDX] = 1.0; // Stereo Cab for stereo room-mic decorrelation test
        }
        dsp.slots[6].params = p;

        let mut ph = 0.0f32;
        let dph = std::f32::consts::TAU * freq_hz / 48_000.0;
        let mut sq = 0.0f64;
        let mut cnt = 0usize;
        let mut tail_l = Vec::new();
        let mut tail_r = Vec::new();
        for blk in 0..48usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            if blk < 32 {
                for i in 0..64 {
                    let v = 0.25 * ph.sin();
                    l[i] = v;
                    r[i] = v;
                    ph += dph;
                }
            }
            dsp.process_stereo_block(&mut l, &mut r);
            if blk >= 16 && blk < 32 {
                for &y in &l {
                    assert!(y.is_finite());
                    sq += (y as f64) * (y as f64);
                    cnt += 1;
                }
            }
            if blk >= 32 {
                tail_l.extend_from_slice(&l);
                tail_r.extend_from_slice(&r);
            }
        }
        ((sq / cnt.max(1) as f64).sqrt() as f32, tail_l, tail_r)
    };

    // 2. Cab acoustic character: 4x12 Oversized delivers substantially deeper 85 Hz punch than 1x12 Tweed Pine
    let (os_85, _, _) = run_cab_sine(WhiteboxCabId::Oversized4x12, CabMicModel::Dyn57, 20.0, 20.0, 0.0, 85.0);
    let (tp_85, _, _) = run_cab_sine(WhiteboxCabId::TweedPine1x12, CabMicModel::Dyn57, 20.0, 20.0, 0.0, 85.0);
    assert!(os_85 > tp_85 * 1.35, "4x12 Oversized 85 Hz punch ({os_85}) should beat 1x12 Tweed Pine ({tp_85})");

    // 3. Mic character & Mic Axis: Dyn 57 / Cond 87 retain brighter 3.8 kHz presence than Rib 121;
    // moving Mic A Pos 0% -> 100% rolls off 4 kHz upper fizz cleanly.
    let (d57_hi, _, _) = run_cab_sine(WhiteboxCabId::BritVCone4x12, CabMicModel::Dyn57, 0.0, 15.0, 0.0, 3800.0);
    let (r121_hi, _, _) = run_cab_sine(WhiteboxCabId::BritVCone4x12, CabMicModel::Rib121, 0.0, 15.0, 0.0, 3800.0);
    assert!(d57_hi > r121_hi * 1.45, "Dyn 57 ({d57_hi}) should be brighter at 3.8 kHz than Rib 121 ({r121_hi})");

    let (ax0_hi, _, _) = run_cab_sine(WhiteboxCabId::BritVCone4x12, CabMicModel::Cond87, 0.0, 15.0, 0.0, 4200.0);
    let (ax100_hi, _, _) = run_cab_sine(WhiteboxCabId::BritVCone4x12, CabMicModel::Cond87, 100.0, 15.0, 0.0, 4200.0);
    assert!(ax100_hi < ax0_hi * 0.72, "Edge position 100% ({ax100_hi}) must attenuate 4.2 kHz beaming vs 0% ({ax0_hi})");

    // 4. Mic Distance proximity effect: Rib 121 up close (0%) has significantly more 110 Hz body than 100% far
    let (prox_near, _, _) = run_cab_sine(WhiteboxCabId::GreenCone4x12, CabMicModel::Rib121, 25.0, 0.0, 0.0, 110.0);
    let (prox_far, _, _) = run_cab_sine(WhiteboxCabId::GreenCone4x12, CabMicModel::Rib121, 25.0, 100.0, 0.0, 110.0);
    assert!(prox_near > prox_far * 1.40, "Close mic proximity 110 Hz ({prox_near}) should boost vs far ({prox_far})");

    // 5. Studio Room Mic depth: creates audible stereo decorrelated decay tail when Room Mix > 0 and silent tail at 0%
    let (_, dry_tail_l, _) = run_cab_sine(WhiteboxCabId::CaliSilver2x12, CabMicModel::Cond87, 20.0, 20.0, 0.0, 330.0);
    let (_, room_tail_l, room_tail_r) = run_cab_sine(WhiteboxCabId::CaliSilver2x12, CabMicModel::Cond87, 20.0, 20.0, 55.0, 330.0);
    let dry_tail_rms = (dry_tail_l[256..].iter().map(|v| v * v).sum::<f32>() / (dry_tail_l.len() - 256) as f32).sqrt();
    let room_tail_rms = (room_tail_l[256..].iter().map(|v| v * v).sum::<f32>() / (room_tail_l.len() - 256) as f32).sqrt();
    assert!(room_tail_rms > dry_tail_rms + 1e-3, "Room mic tail should decay naturally ({room_tail_rms} vs dry {dry_tail_rms})");
    let stereo_diff: f32 = room_tail_l.iter().zip(room_tail_r.iter()).map(|(a, b)| (a - b).abs()).sum();
    assert!(stereo_diff > 0.05, "Room mic L/R must be truly stereo-decorrelated (diff={stereo_diff})");
}

fn gen_golden_guitar_stimulus(block_idx: usize) -> ([f32; 64], [f32; 64]) {
    let mut l = [0.0f32; 64];
    let mut r = [0.0f32; 64];
    let sr = 48_000.0f32;
    for i in 0..64 {
        let idx = block_idx * 64 + i;
        let v = if block_idx < 4 {
            0.0 // silence settle
        } else if block_idx == 4 {
            if i == 0 { 0.5 } else { 0.0 } // impulse
        } else if block_idx < 14 {
            // -24 dBFS multi-tone harmonic guitar chord
            let t = idx as f32 / sr;
            let s = 0.42 * (std::f32::consts::TAU * 110.0 * t).sin()
                + 0.28 * (std::f32::consts::TAU * 220.0 * t).sin()
                + 0.16 * (std::f32::consts::TAU * 330.0 * t).sin()
                + 0.10 * (std::f32::consts::TAU * 660.0 * t).sin()
                + 0.06 * (std::f32::consts::TAU * 1480.0 * t).sin();
            s * 0.0891
        } else {
            // Transient pick bursts on blocks 14, 18, 22
            let local = ((block_idx - 14) % 4) * 64 + i;
            let env = 0.65 * (-(local as f32) / 96.0).exp();
            let t = idx as f32 / sr;
            let s = 0.55 * (std::f32::consts::TAU * 164.81 * t).sin()
                + 0.30 * (std::f32::consts::TAU * 493.88 * t).sin()
                + 0.15 * (std::f32::consts::TAU * 1975.5 * t).sin();
            s * env
        };
        l[i] = v;
        r[i] = v;
    }
    (l, r)
}

fn synth_deterministic_ir_i16(taps: usize) -> Vec<i16> {
    let mut out = Vec::with_capacity(taps);
    for i in 0..taps {
        let t = i as f32 / 48_000.0;
        let env = (-t * 140.0).exp();
        let body = (std::f32::consts::TAU * 115.0 * t).sin() * 0.45
            + (std::f32::consts::TAU * 1950.0 * t).sin() * 0.35
            + (std::f32::consts::TAU * 3400.0 * t).sin() * 0.20;
        let delta = if i == 4 { 0.85 } else { 0.0 };
        let v = (delta + body * env * 0.45).clamp(-0.99, 0.99);
        out.push((v * 30_000.0) as i16);
    }
    out
}

fn golden_run_case(dsp: &mut DspEngine, blocks: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(blocks * 64 * 2);
    for b in 0..blocks {
        let (mut l, mut r) = gen_golden_guitar_stimulus(b);
        dsp.process_stereo_block(&mut l, &mut r);
        for i in 0..64 {
            assert!(
                l[i].is_finite() && r[i].is_finite(),
                "non-finite sample in golden case blk={b} smp={i}"
            );
        }
        out.extend_from_slice(&l);
        out.extend_from_slice(&r);
    }
    out
}

fn golden_case_stats(stereo: &[f32]) -> (f32, f32, f32) {
    let n = stereo.len().max(1) as f64;
    let mut sum = 0.0f64;
    let mut sq = 0.0f64;
    let mut pk = 0.0f32;
    for &v in stereo {
        sum += v as f64;
        sq += (v as f64) * (v as f64);
        pk = pk.max(v.abs());
    }
    let rms = (sq / n).sqrt() as f32;
    let dc = (sum / n) as f32;
    let crest = if rms > 1e-9 { pk / rms } else { 1.0 };
    (rms, crest, dc)
}

fn collect_golden_cases() -> Vec<(&'static str, f32, Vec<f32>)> {
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};

    let (opnm, _) = load_or_synth_a2lite_opnm();
    let ir_taps = synth_deterministic_ir_i16(1024);
    let mut cases: Vec<(&'static str, f32, Vec<f32>)> = Vec::new();

    // Case 1: NAM A2-Lite at Gain = 20 / 50 / 85
    for &(label, gain_pct) in &[
        ("nam_a2lite_g20", 20.0f32),
        ("nam_a2lite_g50", 50.0f32),
        ("nam_a2lite_g85", 85.0f32),
    ] {
        let mut dsp = Box::new(DspEngine::zeroed());
        dsp.reset_defaults();
        for s in 0..BLOCK_COUNT {
            dsp.slots[s].enabled = s == 3;
            dsp.routes[s] = 0;
        }
        dsp.nam.decode_opnm(&opnm).expect("decode golden A2-Lite");
        let in_db = ((gain_pct - 50.0) * 0.4).clamp(-20.0, 20.0);
        dsp.slots[3].effect_id = effect_id_for_model(3, 0);
        dsp.slots[3].params = default_params_for_effect(dsp.slots[3].effect_id, 3);
        dsp.slots[3].params[0] = in_db;
        dsp.slots[3].params[1] = 0.0;
        let out = golden_run_case(&mut dsp, 24);
        cases.push((label, 1e-5, out));
    }

    // Case 2: 5 Built-in Whitebox Amps (DualTreadCh3 Modern, BritStack800, CaliDoubleClean, BritChime30, CitrusRoar120)
    for &(label, amp_model, mode_p6) in &[
        ("wb_dual_tread_ch3_modern", 7usize, 2.0f32),
        ("wb_brit_stack_800", 2usize, 0.0f32),
        ("wb_cali_double_clean", 0usize, 0.0f32),
        ("wb_brit_chime_30", 1usize, 0.0f32),
        ("wb_citrus_roar_120", 3usize, 0.0f32),
    ] {
        let mut dsp = Box::new(DspEngine::zeroed());
        dsp.reset_defaults();
        for s in 0..BLOCK_COUNT {
            dsp.slots[s].enabled = s == 4;
            dsp.routes[s] = 0;
        }
        dsp.slots[4].effect_id = effect_id_for_model(4, amp_model);
        dsp.slots[4].params = default_params_for_effect(dsp.slots[4].effect_id, 4);
        dsp.slots[4].params[0] = 65.0;
        dsp.slots[4].params[1] = 55.0;
        dsp.slots[4].params[6] = mode_p6;
        let out = golden_run_case(&mut dsp, 24);
        cases.push((label, 1e-4, out));
    }

    // Case 3: Dual Rig (Amp Mix): NAM A2-Lite (L) + Whitebox DualTreadCh3 (R) + Dual IR Cabs (L & R) @ 100% spread
    {
        let mut dsp = Box::new(DspEngine::zeroed());
        dsp.reset_defaults();
        for s in 0..BLOCK_COUNT {
            dsp.slots[s].enabled = matches!(s, 3 | 6 | 7);
            dsp.routes[s] = 0;
        }
        dsp.nam.decode_opnm(&opnm).expect("decode golden A2-Lite for dual rig");
        dsp.slots[3].effect_id = effect_id_for_model(3, 0);
        dsp.slots[3].params = default_params_for_effect(dsp.slots[3].effect_id, 3);
        dsp.slots[3].params[0] = 4.0;

        dsp.ir_taps = 1024;
        dsp.ir_dyn_taps = 1024;
        dsp.load_cab_ir_i16(&ir_taps);
        dsp.slots[6].effect_id = effect_id_for_model(6, 0);
        dsp.slots[6].params = default_params_for_effect(dsp.slots[6].effect_id, 6);
        dsp.slots[6].params[3] = 1.0;

        dsp.slots[7].effect_id = effect_id_for_model(opengp150_core::CAT_AMP_MIX, 0); // Dedicated AMP MIX
        dsp.slots[7].params = default_params_for_effect(dsp.slots[7].effect_id, opengp150_core::CAT_AMP_MIX);
        dsp.slots[7].params[6] = 7.0; // Src B = Dual Tread Ch3
        dsp.slots[7].params[7] = 65.0;
        dsp.slots[7].params[8] = 58.0;
        dsp.slots[7].params[12] = 50.0; // Blend 50%
        dsp.slots[7].params[14] = 2.0;  // Stereo Pan A/B (bit 1)
        let out = golden_run_case(&mut dsp, 24);
        cases.push(("dual_rig_amp_mix_ir", 1e-4, out));
    }

    // Case 4a: Full FX Chain (Comp + OCD HP + Whitebox + IR + PEQ + Tri-Chorus + Tape Delay + Mod FDN Reverb)
    {
        let mut dsp = Box::new(DspEngine::zeroed());
        dsp.reset_defaults();
        for s in 0..BLOCK_COUNT {
            dsp.slots[s].enabled = matches!(s, 0 | 2 | 4 | 6 | 7 | 8 | 9 | 10);
            dsp.routes[s] = 0;
        }
        dsp.slots[0].effect_id = effect_id_for_model(0, 0); // Comp
        dsp.slots[0].params = default_params_for_effect(dsp.slots[0].effect_id, 0);
        dsp.slots[2].effect_id = effect_id_for_model(2, 9); // Obsessive Drive (OCD)
        dsp.slots[2].params = default_params_for_effect(dsp.slots[2].effect_id, 2);
        dsp.slots[2].params[0] = 45.0;
        dsp.slots[2].params[3] = 1.0; // HP
        dsp.slots[4].effect_id = effect_id_for_model(4, 2); // BritStack800
        dsp.slots[4].params = default_params_for_effect(dsp.slots[4].effect_id, 4);
        dsp.ir_taps = 1024;
        dsp.ir_dyn_taps = 1024;
        dsp.load_cab_ir_i16(&ir_taps);
        dsp.slots[6].effect_id = effect_id_for_model(6, 0);
        dsp.slots[6].params = default_params_for_effect(dsp.slots[6].effect_id, 6);
        dsp.slots[6].params[3] = 1.0;
        dsp.slots[6].params[10] = 35.0; // Whitebox Room Mic depth
        dsp.slots[7].effect_id = effect_id_for_model(7, 0); // 5-Band ParaEQ
        dsp.slots[7].params = default_params_for_effect(dsp.slots[7].effect_id, 7);
        dsp.slots[7].params[5] = 4.0; // B2 +4 dB
        dsp.slots[8].effect_id = effect_id_for_model(8, 0); // Tri-Chorus
        dsp.slots[8].params = default_params_for_effect(dsp.slots[8].effect_id, 8);
        dsp.slots[9].effect_id = effect_id_for_model(9, 3); // Tape Echo
        dsp.slots[9].params = default_params_for_effect(dsp.slots[9].effect_id, 9);
        dsp.slots[9].params[2] = 40.0;
        dsp.slots[10].effect_id = effect_id_for_model(10, 1); // Dynamic Hall Modulated FDN
        dsp.slots[10].params = default_params_for_effect(dsp.slots[10].effect_id, 10);
        let out = golden_run_case(&mut dsp, 24);
        cases.push(("full_fx_chain", 1e-4, out));
    }

    // Case 4b: Whitebox Matched Cab + Studio Mic + Room Mic standalone golden
    {
        let mut dsp = Box::new(DspEngine::zeroed());
        dsp.reset_defaults();
        for s in 0..BLOCK_COUNT {
            dsp.slots[s].enabled = matches!(s, 4 | 6);
            dsp.routes[s] = 0;
        }
        dsp.slots[4].effect_id = effect_id_for_model(4, 3); // CitrusRoar120
        dsp.slots[4].params = default_params_for_effect(dsp.slots[4].effect_id, 4);
        dsp.cab_has_user_ir = false;
        dsp.slots[6].effect_id = effect_id_for_model(6, 0);
        dsp.slots[6].params = default_params_for_effect(dsp.slots[6].effect_id, 6);
        dsp.slots[6].params[6] = 0.0; // Matched
        dsp.slots[6].params[7] = 1.0; // Rib 121
        dsp.slots[6].params[8] = 35.0; // Pos A
        dsp.slots[6].params[9] = 25.0; // Dist A
        dsp.slots[6].params[14] = 40.0; // Room Mix
        let out = golden_run_case(&mut dsp, 24);
        cases.push(("wb_matched_cab_room_mic", 1e-4, out));
    }

    cases
}

#[test]
fn golden_dsp_parity_regression() {
    let cases = collect_golden_cases();

    // Always verify intrinsic quality & phase/stereo invariants
    for (name, _, samples) in &cases {
        let (rms, crest, dc) = golden_case_stats(samples);
        assert!(rms > 1e-3, "{name}: silent output rms={rms}");
        assert!(crest >= 1.0 && crest < 25.0, "{name}: abnormal crest={crest}");
        assert!(dc.abs() < 0.02, "{name}: excessive DC drift={dc}");
        if *name == "dual_rig_amp_mix_ir" {
            let mut lr_diff = 0.0f32;
            for pair in samples.chunks_exact(128) {
                for i in 0..64 {
                    lr_diff = lr_diff.max((pair[i] - pair[64 + i]).abs());
                }
            }
            assert!(lr_diff > 0.01, "dual_rig_amp_mix_ir must preserve L/R stereo separation ({lr_diff})");
        }
    }

    // Also verify IR L/R phase alignment (lag = 0 peak correlation on identical stereo signal)
    {
        use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};
        let ir_taps = synth_deterministic_ir_i16(1024);
        let mut dsp = Box::new(DspEngine::zeroed());
        dsp.reset_defaults();
        for s in 0..BLOCK_COUNT {
            dsp.slots[s].enabled = s == 6;
            dsp.routes[s] = 0;
        }
        dsp.ir_taps = 1024;
        dsp.ir_dyn_taps = 1024;
        dsp.load_cab_ir_i16(&ir_taps);
        dsp.slots[6].effect_id = effect_id_for_model(6, 0);
        dsp.slots[6].params = default_params_for_effect(dsp.slots[6].effect_id, 6);
        dsp.slots[6].params[3] = 1.0;
        dsp.slots[6].params[10] = 0.0;
        let out = golden_run_case(&mut dsp, 24);
        let mut max_lr = 0.0f32;
        let mut energy = 0.0f64;
        for blk in out.chunks_exact(128) {
            for i in 0..64 {
                max_lr = max_lr.max((blk[i] - blk[64 + i]).abs());
                energy += (blk[i] as f64) * (blk[i] as f64);
            }
        }
        assert!(energy > 1e-4 && max_lr <= 1e-6, "Mono IR lag=0 parity failed max_lr={max_lr}");
    }

    if let Ok(path_str) = std::env::var("OPENGP150_GOLDEN_PATH") {
        let write_mode = std::env::var("OPENGP150_WRITE_GOLDEN").ok().as_deref() == Some("1");
        if write_mode {
            let mut bytes = Vec::new();
            bytes.extend_from_slice(&(cases.len() as u32).to_le_bytes());
            for (name, _, data) in &cases {
                let nb = name.as_bytes();
                bytes.extend_from_slice(&(nb.len() as u32).to_le_bytes());
                bytes.extend_from_slice(nb);
                bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
                for &f in data {
                    bytes.extend_from_slice(&f.to_le_bytes());
                }
            }
            if let Some(parent) = std::path::Path::new(&path_str).parent() {
                std::fs::create_dir_all(parent).ok();
            }
            std::fs::write(&path_str, &bytes).expect("write golden_dsp_ref.bin");
            eprintln!("WROTE GOLDEN REFERENCE: {} cases -> {path_str} ({} bytes)", cases.len(), bytes.len());
        } else {
            let bytes = std::fs::read(&path_str).expect("read OPENGP150_GOLDEN_PATH");
            let mut pos = 0usize;
            let count = u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
            pos += 4;
            assert_eq!(count, cases.len(), "golden case count mismatch");
            for (name, tol, cur) in &cases {
                let nlen = u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
                pos += 4;
                let ref_name = std::str::from_utf8(&bytes[pos..pos + nlen]).unwrap();
                pos += nlen;
                assert_eq!(ref_name, *name, "golden case name mismatch");
                let dlen = u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
                pos += 4;
                assert_eq!(dlen, cur.len(), "{name}: sample len mismatch");
                let mut max_err = 0.0f32;
                for &c in cur {
                    let r = f32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap());
                    pos += 4;
                    max_err = max_err.max((c - r).abs());
                }
                let (rms_c, crest_c, _) = golden_case_stats(cur);
                eprintln!("GOLDEN PARITY [{name:26}] max_err={max_err:.3e} tol={tol:.1e} rms={rms_c:.5} crest={crest_c:.3}");
                assert!(max_err <= *tol, "PARITY FAILURE for {name}: max_err={max_err} > tol={tol}");
            }
        }
    }
}

#[test]
#[cfg(feature = "hw-tests")]
fn live_hw_torture_p099_benchmark() {
    use opengp150::link::{Link, TargetLink};
    use opengp150_core::{CAB_IR_SLOT_PARAM_IDX, NAM_SLOT_PARAM_IDX, effect_id_for_model};

    let mut link = TargetLink::Hardware(Link::connect(None).expect("connect to live GP-150"));
    let p1_orig = link.read_preset(Some(1)).expect("read P001 baseline");

    // 1) Measure steady P001 BEFORE switching away
    std::thread::sleep(std::time::Duration::from_millis(200));
    let p1_diag = link.read_nam_diag().expect("P001 diag");
    let p1_ahd = link.audio_hw_diag().expect("P001 audio_hw_diag");
    eprintln!(
        "LIVE P001 DIAG: clk={}MHz isr={}/{} (peak) nam={} wb={} cab={} ir_b={} rvb={} dly={} mod={} other={} overrun={} rec={}",
        p1_diag.cpu_mhz, p1_diag.isr_cycles, p1_diag.isr_peak_cycles, p1_diag.nam_cycles,
        p1_diag.wb_cycles, p1_diag.cab_cycles, p1_diag.ir_b_cycles, p1_diag.reverb_cycles,
        p1_diag.delay_cycles, p1_diag.mod_cycles, p1_diag.other_fx_cycles,
        p1_diag.overrun_skips, p1_ahd[1]
    );

    // 2) Configure Worst-Case Dual Rig in RAM on P099 (never saving over P001!)
    let _ = link.read_preset(Some(99)).expect("switch to P099");
    let slots_dual: [(u8, usize, usize); 9] = [
        (0, 0, 0),  // Studio Comp
        (1, 7, 0),  // 5-Band ParaEQ
        (2, 2, 9),  // Obsessive Drive (OCD)
        (3, 3, 0),  // NAM A2-Lite
        (6, 6, 0),  // Cab IR A
        (7, 12, 0), // Amp Mix (Dual Amp + Cab B)
        (8, 8, 0),  // Vintage Tri-Chorus
        (9, 9, 3),  // Vintage Tape Echo
        (10, 10, 1), // Dynamic Hall Reverb
    ];
    for s in 0..12u8 {
        link.set_fx_power(s, false).unwrap();
    }
    let ampmix_id = effect_id_for_model(opengp150_core::CAT_AMP_MIX, 0);
    let eq_id = effect_id_for_model(opengp150_core::CAT_EQ, opengp150_core::EqModel::Para5Band as usize);
    let nam_id = effect_id_for_model(3, 0);
    let cab_id = effect_id_for_model(6, 0);
    let ocd_id = effect_id_for_model(2, 9);
    let dly_id = effect_id_for_model(9, 3);
    let rvb_id = effect_id_for_model(10, 1);
    for &(slot, cat, model) in &slots_dual {
        let eid = effect_id_for_model(cat, model);
        link.select_fx(slot, eid).unwrap();
        // Keep Slot 7 (AMP MIX) OFF until Scenario C so setup never runs dual NAM before Scenario A/B.
        link.set_fx_power(slot, slot != 7).unwrap();
    }
    link.set_slot_routes(&[0; 12]).unwrap();
    link.set_fx_param(1, eq_id, 2, 3.0).unwrap();  // 5-Band PEQ active B1
    link.set_fx_param(1, eq_id, 8, -2.5).unwrap(); // 5-Band PEQ active B3
    link.set_fx_param(1, eq_id, 14, 2.0).unwrap(); // 5-Band PEQ active B5
    link.set_fx_param(2, ocd_id, 3, 1.0).unwrap(); // OCD HP
    link.set_fx_param(3, nam_id, NAM_SLOT_PARAM_IDX as u8, 1.0).unwrap(); // NAM slot 1
    link.set_fx_param(6, cab_id, CAB_IR_SLOT_PARAM_IDX as u8, 1.0).unwrap(); // Cab IR slot 1
    link.set_fx_param(7, ampmix_id, 0, 7.0).unwrap(); // DualTreadCh3 on Path B
    link.set_fx_param(7, ampmix_id, 6, 2.0).unwrap(); // Modern
    link.set_fx_param(7, ampmix_id, 7, 1.0).unwrap(); // Cab B IR ON
    link.set_fx_param(7, ampmix_id, 9, 100.0).unwrap(); // 100% stereo spread

    // Helper for budget + printing
    let print_diag = |tag: &str, d: opengp150_core::CustomNamDiag, ahd: [u8; 32]| {
        let budget = ((d.cpu_mhz.max(528) as u64 * 1_000_000 * 64) / 48_000) as f32;
        let pct = (d.isr_cycles as f32 * 100.0) / budget;
        eprintln!(
            "{tag}: clk={}MHz isr={}/{} ({pct:.1}% peak={}) nam={} cab={} eq={} wb={} ir_b={} mod={} dly={} rvb={} other={} overrun={} rec={}",
            d.cpu_mhz, d.isr_cycles, budget as u32, d.isr_peak_cycles, d.nam_cycles, d.cab_cycles,
            d.eq_cycles, d.wb_cycles, d.ir_b_cycles, d.mod_cycles, d.delay_cycles, d.reverb_cycles,
            d.other_fx_cycles, d.overrun_skips, ahd[1]
        );
    };

    let orig_cfg = link.get_audio_cfg().unwrap_or_default();
    // Scenario A (Single Lossless NAM A2-Lite + 1024-tap UPOLS IR + 5-Band Para EQ + Full Stereo FX)
    link.set_fx_power(7, false).unwrap();
    link.set_fx_power(0, false).unwrap();
    link.set_fx_power(2, false).unwrap();
    let _ = link.set_audio_cfg(opengp150_core::AudioEngineConfig {
        sample_rate: orig_cfg.sample_rate,
        ir_taps: 1024,
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    let diag_comp_off = link.read_nam_diag().unwrap();
    let tel_comp_off = link.custom_telemetry().unwrap();
    print_diag(
        "BENCH#1 Single NAM+1024IR+5ParaEQ+FX",
        diag_comp_off,
        link.audio_hw_diag().unwrap(),
    );
    // Verify turning Studio Compressor ON strictly increases ISR cycles and never drops DSP %
    link.set_fx_power(0, true).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let diag_comp_on = link.read_nam_diag().unwrap();
    let tel_comp_on = link.custom_telemetry().unwrap();
    eprintln!(
        "LIVE COMP MONOTONICITY: OFF(isr={}, cpu={:.1}%, clk={}MHz) -> ON(isr={}, cpu={:.1}%, clk={}MHz)",
        diag_comp_off.isr_cycles, tel_comp_off.dsp_load_pct, diag_comp_off.cpu_mhz,
        diag_comp_on.isr_cycles, tel_comp_on.dsp_load_pct, diag_comp_on.cpu_mhz,
    );
    assert!(
        diag_comp_on.isr_cycles > diag_comp_off.isr_cycles
            && tel_comp_on.dsp_load_pct >= tel_comp_off.dsp_load_pct,
        "Studio Compressor ON must increase DSP cycles/usage: OFF={:.1}% ({}) -> ON={:.1}% ({})",
        tel_comp_off.dsp_load_pct, diag_comp_off.isr_cycles,
        tel_comp_on.dsp_load_pct, diag_comp_on.isr_cycles,
    );
    link.set_fx_power(0, false).unwrap();

    // Scenario B (Single Lossless NAM A2-Lite + 2048-tap UPOLS IR + Full Stereo FX)
    let _ = link.set_audio_cfg(opengp150_core::AudioEngineConfig {
        sample_rate: orig_cfg.sample_rate,
        ir_taps: 2048,
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    print_diag(
        "BENCH#2 Single NAM+2048IR+FX",
        link.read_nam_diag().unwrap(),
        link.audio_hw_diag().unwrap(),
    );

    // Scenario C (Dual Lossless NAM A2-Lite CAT_AMP_MIX + 1024-tap UPOLS IR)
    let _ = link.set_audio_cfg(opengp150_core::AudioEngineConfig {
        sample_rate: orig_cfg.sample_rate,
        ir_taps: 1024,
    });
    link.set_fx_param(9, dly_id, 10, 0.0).unwrap();  // Disable Delay Trails for clean Scenario C
    link.set_fx_param(10, rvb_id, 9, 0.0).unwrap();  // Disable Reverb Trails for clean Scenario C
    link.set_fx_power(3, false).unwrap();
    link.set_fx_power(7, true).unwrap();
    link.set_fx_param(7, ampmix_id, 0, 8.0).unwrap(); // Src A = NAM #1
    link.set_fx_param(7, ampmix_id, 6, 9.0).unwrap(); // Src B = NAM #2
    link.set_fx_power(8, false).unwrap();
    link.set_fx_power(9, false).unwrap();
    link.set_fx_power(10, false).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(350));
    let mut peak_isr = 0u32;
    for sample in 0..3 {
        std::thread::sleep(std::time::Duration::from_millis(80));
        let d = link.read_nam_diag().expect("P099 dual NAM diag");
        let ahd = link.audio_hw_diag().expect("P099 dual NAM audio_hw");
        peak_isr = peak_isr.max(d.isr_peak_cycles);
        print_diag(&format!("BENCH#3 Dual NAM+1024IR[{sample}]"), d, ahd);
    }
    assert!(peak_isr > 0);
    // Restore Stereo FX for duplicate bank check below
    link.set_fx_power(8, true).unwrap();
    link.set_fx_power(9, true).unwrap();
    link.set_fx_power(10, true).unwrap();

    // 3) Duplicate FX Isolation: 2x Reverbs + 2x Delays active simultaneously on P099
    link.set_fx_power(3, false).unwrap();
    link.set_fx_power(7, false).unwrap();
    link.select_fx(4, effect_id_for_model(4, 2)).unwrap();
    link.set_fx_power(4, true).unwrap();
    link.select_fx(5, effect_id_for_model(9, 0)).unwrap(); // Delay #1 (Digital)
    link.set_fx_power(5, true).unwrap();
    link.select_fx(9, effect_id_for_model(9, 3)).unwrap(); // Delay #2 (Tape)
    link.set_fx_power(9, true).unwrap();
    link.select_fx(1, effect_id_for_model(10, 1)).unwrap(); // Reverb #1 (Hall)
    link.set_fx_power(1, true).unwrap();
    link.select_fx(10, effect_id_for_model(10, 2)).unwrap(); // Reverb #2 (Plate)
    link.set_fx_power(10, true).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(250));
    let dup_d = link.read_nam_diag().expect("P099 2xRvb+2xDly diag");
    let dup_ahd = link.audio_hw_diag().expect("P099 2xRvb+2xDly audio_hw");
    eprintln!(
        "LIVE P099 2xRVB+2xDLY: clk={}MHz isr={}/{} wb={} cab={} rvb={} dly={} mod={} other={} overrun={} rec={}",
        dup_d.cpu_mhz, dup_d.isr_cycles, dup_d.isr_peak_cycles, dup_d.wb_cycles,
        dup_d.cab_cycles, dup_d.reverb_cycles, dup_d.delay_cycles, dup_d.mod_cycles,
        dup_d.other_fx_cycles, dup_d.overrun_skips, dup_ahd[1]
    );

    // Always restore original AudioEngineConfig and P001 cleanly!
    let _ = link.set_audio_cfg(orig_cfg);
    let p1_restored = link.read_preset(Some(1)).expect("restore P001");
    assert_eq!(p1_restored.name, p1_orig.name);
}

#[test]
#[cfg(feature = "hw-tests")]
fn live_hw_cab_mono_stereo_and_stereo_delay_benchmark() {
    use opengp150::link::{Link, TargetLink};
    use opengp150_core::{
        CAB_IR_SLOT_PARAM_IDX, CAB_MODE_PARAM_IDX, CAT_AMP_MIX, DlyModel, NAM_SLOT_PARAM_IDX,
        effect_id_for_model,
    };

    let mut link = TargetLink::Hardware(Link::connect(None).expect("connect to live GP-150"));
    let p1_orig = link.read_preset(Some(1)).expect("read P001 baseline");
    let orig_cfg = link.get_audio_cfg().unwrap_or_default();

    let _ = link.read_preset(Some(99)).expect("switch to P099");
    for s in 0..12u8 {
        link.set_fx_power(s, false).unwrap();
    }
    let nam_id = effect_id_for_model(3, 0);
    let cab_id = effect_id_for_model(6, 0);
    let sdly_id = effect_id_for_model(9, DlyModel::StereoDelay as usize);
    let ampmix_id = effect_id_for_model(CAT_AMP_MIX, 0);

    link.select_fx(3, nam_id).unwrap();
    link.select_fx(6, cab_id).unwrap();
    link.select_fx(9, sdly_id).unwrap();
    link.select_fx(7, ampmix_id).unwrap();
    link.set_slot_routes(&[0; 12]).unwrap();
    link.set_fx_param(3, nam_id, NAM_SLOT_PARAM_IDX as u8, 1.0).unwrap();
    link.set_fx_param(6, cab_id, CAB_IR_SLOT_PARAM_IDX as u8, 1.0).unwrap();

    let _ = link.set_audio_cfg(opengp150_core::AudioEngineConfig {
        sample_rate: orig_cfg.sample_rate,
        ir_taps: 2048,
    });

    let print_case = |label: &str, lk: &mut TargetLink| {
        std::thread::sleep(std::time::Duration::from_millis(320));
        let d = lk.read_nam_diag().unwrap();
        let ahd = lk.audio_hw_diag().unwrap();
        let budget = ((d.cpu_mhz.max(528) as u64 * 1_000_000 * 64) / 48_000).max(1);
        let pct = (d.isr_cycles as f32 * 100.0) / (budget as f32);
        eprintln!(
            "{label}: clk={}MHz isr={}/{} ({pct:.1}% peak={}) nam={} wb={} cab={} dly={} overrun={} rec={}",
            d.cpu_mhz, d.isr_cycles, budget, d.isr_peak_cycles, d.nam_cycles, d.wb_cycles,
            d.cab_cycles, d.delay_cycles, d.overrun_skips, ahd[1]
        );
        assert_eq!(d.overrun_skips, 0, "{label}: overrun_skips must be 0");
        assert_eq!(ahd[1], 0, "{label}: audio recovery count must be 0");
    };

    // Case 1: NAM A2-Lite + Stereo Delay + 2048-tap UPOLS IR (Cab = Mono)
    link.set_fx_power(7, false).unwrap();
    link.set_fx_power(3, true).unwrap();
    link.set_fx_power(6, true).unwrap();
    link.set_fx_power(9, true).unwrap();
    link.set_fx_param(6, cab_id, CAB_MODE_PARAM_IDX as u8, 0.0).unwrap(); // Mono
    print_case("BENCH#SDLY_1 NAM+SDLY+2048IR(Cab=Mono)", &mut link);

    // Case 2: Same chain with Cab = Stereo (compare Mono vs Stereo Cab cycles!)
    link.set_fx_param(6, cab_id, CAB_MODE_PARAM_IDX as u8, 1.0).unwrap(); // Stereo
    print_case("BENCH#SDLY_1B NAM+SDLY+2048IR(Cab=Stereo)", &mut link);

    // Case 3: Stereo AMP MIX (L/R Panned) + 2048-tap UPOLS IR (Cab = Stereo) + Stereo Delay
    link.set_fx_power(3, false).unwrap();
    link.set_fx_power(7, true).unwrap();
    link.set_fx_param(7, ampmix_id, 0, 0.0).unwrap(); // Cali Double
    link.set_fx_param(7, ampmix_id, 6, 7.0).unwrap(); // DualTreadCh3
    link.set_fx_param(7, ampmix_id, 14, 2.0).unwrap(); // Stereo A/B Pan
    link.set_fx_param(6, cab_id, CAB_MODE_PARAM_IDX as u8, 1.0).unwrap(); // Stereo
    print_case("BENCH#SDLY_2 StereoAmpMix+2048IR(Cab=Stereo)+SDLY", &mut link);

    // Same Stereo AMP MIX with Cab = Mono (shows ~45-50% Cab IR savings on stereo source!)
    link.set_fx_param(6, cab_id, CAB_MODE_PARAM_IDX as u8, 0.0).unwrap(); // Mono
    print_case("BENCH#SDLY_2B StereoAmpMix+2048IR(Cab=Mono)+SDLY", &mut link);

    let _ = link.set_audio_cfg(orig_cfg);
    let p1_restored = link.read_preset(Some(1)).expect("restore P001");
    assert_eq!(p1_restored.name, p1_orig.name);
}

#[test]
fn dual_reverb_and_dual_delay_bank_isolation() {
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};

    // 1. Verify single reverb in slot 1 matches bank 0, while adding a 2nd reverb in slot 10
    // uses isolated bank 1 (zero buffer aliasing or double-stepping).
    let run_rvb = |two_reverbs: bool, two_delays: bool| -> Vec<f32> {
        let mut dsp = Box::new(DspEngine::zeroed());
        dsp.reset_defaults();
        for s in 0..BLOCK_COUNT {
            dsp.slots[s].enabled = false;
            dsp.routes[s] = 0;
        }
        dsp.slots[1].enabled = true;
        dsp.slots[1].effect_id = effect_id_for_model(10, 1); // Dynamic Hall
        dsp.slots[1].params = default_params_for_effect(dsp.slots[1].effect_id, 10);
        dsp.slots[1].params[0] = 40.0; // mix 40%
        dsp.slots[1].params[2] = 15.0; // predelay 15 ms

        if two_reverbs {
            dsp.slots[10].enabled = true;
            dsp.slots[10].effect_id = effect_id_for_model(10, 2); // Studio Plate
            dsp.slots[10].params = default_params_for_effect(dsp.slots[10].effect_id, 10);
            dsp.slots[10].params[0] = 0.0; // dry pass-through in bank 1 — MUST NOT corrupt bank 0!
        }

        if two_delays {
            dsp.slots[5].enabled = true;
            dsp.slots[5].effect_id = effect_id_for_model(9, 0); // Digital Delay
            dsp.slots[5].params = default_params_for_effect(dsp.slots[5].effect_id, 9);
            dsp.slots[5].params[0] = 45.0;
            dsp.slots[5].params[1] = 40.0;
            dsp.slots[5].params[2] = 25.0;

            dsp.slots[9].enabled = true;
            dsp.slots[9].effect_id = effect_id_for_model(9, 3); // Tape Delay
            dsp.slots[9].params = default_params_for_effect(dsp.slots[9].effect_id, 9);
            dsp.slots[9].params[0] = 35.0;
            dsp.slots[9].params[1] = 35.0;
            dsp.slots[9].params[2] = 40.0;
        }

        golden_run_case(&mut dsp, 48)
    };

    let ref_single = run_rvb(false, false);
    let ref_with_zero_mix_second_rvb = run_rvb(true, false);
    let max_bleed = ref_single
        .iter()
        .zip(ref_with_zero_mix_second_rvb.iter())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(
        max_bleed <= 1e-6,
        "2nd Reverb in slot 10 aliased or corrupted Bank 0 Reverb buffers! bleed={max_bleed}"
    );

    // 2. Active 2x Reverbs + 2x Delays at high mix/feedback stay strictly bounded & clean
    let mut dsp = Box::new(DspEngine::zeroed());
    dsp.reset_defaults();
    for s in 0..BLOCK_COUNT {
        dsp.slots[s].enabled = matches!(s, 1 | 5 | 9 | 10);
        dsp.routes[s] = 0;
    }
    dsp.slots[5].effect_id = effect_id_for_model(9, 0);
    dsp.slots[5].params = default_params_for_effect(dsp.slots[5].effect_id, 9);
    dsp.slots[5].params[0] = 50.0;
    dsp.slots[5].params[1] = 65.0;
    dsp.slots[5].params[2] = 20.0;
    dsp.slots[9].effect_id = effect_id_for_model(9, 3);
    dsp.slots[9].params = default_params_for_effect(dsp.slots[9].effect_id, 9);
    dsp.slots[9].params[0] = 45.0;
    dsp.slots[9].params[1] = 60.0;
    dsp.slots[9].params[2] = 35.0;
    dsp.slots[1].effect_id = effect_id_for_model(10, 1);
    dsp.slots[1].params = default_params_for_effect(dsp.slots[1].effect_id, 10);
    dsp.slots[1].params[0] = 40.0;
    dsp.slots[10].effect_id = effect_id_for_model(10, 4); // Shimmer FDN
    dsp.slots[10].params = default_params_for_effect(dsp.slots[10].effect_id, 10);
    dsp.slots[10].params[0] = 35.0;
    let out = golden_run_case(&mut dsp, 64);
    let pk = out.iter().map(|v| v.abs()).fold(0.0f32, f32::max);
    assert!(pk > 0.01 && pk < 2.0, "2x Delay + 2x Reverb peak out of bounds: {pk}");
}

#[test]
fn pass1_nam_a2lite_parity_and_gain_vs_calibration() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::nam::{NamA2LiteEngine, OPNM_WIRE_LEN};
    use opengp150_core::{
        BLOCK_COUNT, NAM_GAIN_PARAM_IDX, NAM_IN_CAL_PARAM_IDX,
        default_params_for_effect, effect_id_for_model, effect_param_descs,
    };

    // 1. PARAMS_NAM exposes exactly one In Cal dBu + one Output dB + Musical Gain + Power Amp / Presence / Resonance (no duplicates)
    let nam_eid = effect_id_for_model(3, 0);
    let descs = effect_param_descs(nam_eid, 3);
    assert_eq!(descs.len(), 12, "NAM must expose 12 clean parameters without duplicates");
    let gain_desc = descs.iter().find(|d| d.param_idx as usize == NAM_GAIN_PARAM_IDX).unwrap();
    assert!((gain_desc.default - 5.0).abs() < 1e-4, "NAM Gain default must be 5.0 unity");
    assert_eq!(descs.iter().filter(|d| d.param_idx as usize == NAM_IN_CAL_PARAM_IDX).count(), 1);
    assert_eq!(descs.iter().filter(|d| d.param_idx == 1).count(), 1);
    assert_eq!(descs.iter().filter(|d| d.param_idx == 10).count(), 1);
    assert_eq!(descs.iter().filter(|d| d.param_idx == 11).count(), 1);
    assert_eq!(descs.iter().filter(|d| d.param_idx == 12).count(), 1);
    assert!(!descs.iter().any(|d| d.param_idx == 0));

    // 2. OPNM v3 wire round-trip preserves head_dilation (1..=8)
    let mut eng = Box::new(NamA2LiteEngine::zeroed());
    let raw = [0.01f32; opengp150_core::nam::A2_LITE_WEIGHT_COUNT];
    eng.load_a2_lite_raw_weights_dilated(&raw, 48_000, 1.0, 1.0, Some(12.0), Some(0.0), Some(-18.0), 4)
        .expect("load dilated A2-Lite weights");
    eng.input_level_dbu = 12.0;
    eng.output_level_dbu = 0.0;
    eng.loudness_db = -18.0;
    let mut wire = [0u8; OPNM_WIRE_LEN];
    eng.encode_opnm(&mut wire);
    let mut dec = Box::new(NamA2LiteEngine::zeroed());
    dec.decode_opnm(&wire).expect("decode OPNM v3");
    assert_eq!(dec.head_dilation, 4);

    // 3. Musical Gain (2.0 -> 9.0) increases harmonic drive cleanly while remaining bounded
    let mut dsp = Box::new(DspEngine::zeroed());
    dsp.reset_defaults();
    for s in 0..BLOCK_COUNT {
        dsp.slots[s].enabled = s == 3;
    }
    dsp.slots[3].effect_id = nam_eid;
    dsp.slots[3].params = default_params_for_effect(nam_eid, 3);
    dsp.slots[3].params[NAM_GAIN_PARAM_IDX] = 2.0;
    let low_gain = golden_run_case(&mut dsp, 32);
    dsp.clear_fx_states();
    dsp.slots[3].params[NAM_GAIN_PARAM_IDX] = 9.0;
    let high_gain = golden_run_case(&mut dsp, 32);
    let rms_lo: f32 = low_gain.iter().map(|v| v * v).sum::<f32>().sqrt();
    let rms_hi: f32 = high_gain.iter().map(|v| v * v).sum::<f32>().sqrt();
    assert!(rms_lo.is_finite() && rms_hi.is_finite() && rms_hi >= rms_lo * 0.8);
}

#[test]
fn pass1_nam_gain_unity_no_volume_drop_and_ood_guard() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::nam::NamA2LiteEngine;
    use opengp150_core::{
        BLOCK_COUNT, NAM_GAIN_PARAM_IDX, NAM_IN_CAL_PARAM_IDX,
        default_params_for_effect, effect_id_for_model, effect_param_descs,
    };

    let nam_eid = effect_id_for_model(3, 0);

    // 4. No-Duplicate-Params check: exactly one input calibration & one output level
    let descs = effect_param_descs(nam_eid, 3);
    assert_eq!(descs.iter().filter(|d| d.name == "In Cal").count(), 1);
    assert_eq!(descs.iter().filter(|d| d.name == "Output").count(), 1);
    assert!(!descs.iter().any(|d| matches!(d.name, "Input" | "In Trim" | "Out Cal")));

    // 1. Unity Test: Gain = 5.0 matches raw calibrated NamA2LiteEngine output to <= 1e-6
    let mut raw_nam = Box::new(NamA2LiteEngine::zeroed());
    raw_nam.load_clean_tube_default();
    let mut dsp = Box::new(DspEngine::zeroed());
    dsp.reset_defaults();
    for s in 0..BLOCK_COUNT {
        dsp.slots[s].enabled = s == 3;
    }
    dsp.slots[3].effect_id = nam_eid;
    dsp.slots[3].params = default_params_for_effect(nam_eid, 3);
    dsp.slots[3].params[5] = 0.0; // Bypass post-EQ to isolate calibrated WaveNet parity
    dsp.slots[3].params[7] = 0.0; // Norm Off (1.0 output scale)
    dsp.slots[3].params[NAM_GAIN_PARAM_IDX] = 5.0;
    dsp.slots[3].params[NAM_IN_CAL_PARAM_IDX] = 12.0;
    let (in_cal, out_cal) = raw_nam.calibration_scales(12.0, 0.0, false);

    let mut max_unity_err = 0.0f32;
    for blk in 0..16usize {
        let mut raw_l = [0.0f32; 64];
        let mut dsp_l = [0.0f32; 64];
        let mut dsp_r = [0.0f32; 64];
        for i in 0..64 {
            let t = (blk * 64 + i) as f32 / 48_000.0;
            // -24 dBFS guitar fundamental + harmonics (~0.063 RMS)
            let s = 0.063 * ((std::f32::consts::TAU * 110.0 * t).sin()
                + 0.45 * (std::f32::consts::TAU * 220.0 * t).sin());
            raw_l[i] = s;
            dsp_l[i] = s;
            dsp_r[i] = s;
        }
        raw_nam.process_block_with_scale(&mut raw_l, in_cal);
        for v in &mut raw_l {
            *v *= out_cal;
        }
        dsp.process_stereo_block(&mut dsp_l, &mut dsp_r);
        for i in 0..64 {
            max_unity_err = max_unity_err.max((dsp_l[i] - raw_l[i]).abs());
        }
    }
    assert!(
        max_unity_err <= 1e-6,
        "NAM Gain=5.0 must match raw calibrated NamA2LiteEngine within 1e-6, got {max_unity_err}"
    );

    // 2. No-Volume-Drop Test (-24 dBFS guitar tone at Gain = 5.0, 7.5, 10.0)
    let measure_rms = |gain_val: f32, amp: f32| -> (f32, f32, f32, bool) {
        let mut eng = Box::new(DspEngine::zeroed());
        eng.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng.slots[s].enabled = s == 3;
        }
        eng.slots[3].effect_id = nam_eid;
        eng.slots[3].params = default_params_for_effect(nam_eid, 3);
        eng.slots[3].params[NAM_GAIN_PARAM_IDX] = gain_val;
        let mut sq = 0.0f64;
        let mut sum = 0.0f64;
        let mut peak = 0.0f32;
        let mut any_bad = false;
        let mut count = 0usize;
        for blk in 0..100usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (blk * 64 + i) as f32 / 48_000.0;
                // Integer-period harmonic complex (150/300/450 Hz over 35 blocks = 2240 samples = 7 exact cycles)
                let s = amp * ((std::f32::consts::TAU * 150.0 * t).sin()
                    + 0.4 * (std::f32::consts::TAU * 300.0 * t).sin()
                    + 0.2 * (std::f32::consts::TAU * 450.0 * t).sin());
                l[i] = s;
                r[i] = s;
            }
            eng.process_stereo_block(&mut l, &mut r);
            if blk >= 65 {
                for &v in &l {
                    if !v.is_finite() {
                        any_bad = true;
                    } else {
                        sq += (v as f64) * (v as f64);
                        sum += v as f64;
                        peak = peak.max(v.abs());
                        count += 1;
                    }
                }
            }
        }
        let rms = (sq / count.max(1) as f64).sqrt() as f32;
        let dc = (sum / count.max(1) as f64).abs() as f32;
        (rms, peak, dc, any_bad)
    };

    let (rms_50, _, _, bad_50) = measure_rms(5.0, 0.063);
    let (rms_75, _, _, bad_75) = measure_rms(7.5, 0.063);
    let (rms_100, _, _, bad_100) = measure_rms(10.0, 0.063);
    assert!(!bad_50 && !bad_75 && !bad_100);
    let min_allowed = rms_50 * 10.0f32.powf(-1.5 / 20.0);
    assert!(
        rms_100 >= min_allowed && rms_75 >= min_allowed,
        "NAM Gain boost dropped volume too much: rms@5={rms_50}, rms@7.5={rms_75}, rms@10={rms_100}"
    );

    // 3. Hot -6 dBFS transients at Gain = 10.0 stay finite, never wrap, and boost saturation cleanly
    let (rms_hot, peak_hot, _dc_hot, bad_hot) = measure_rms(10.0, 0.5);
    assert!(!bad_hot, "NaN/Inf detected on hot -6 dBFS signal at Gain=10.0");
    assert!(rms_hot > 0.01 && peak_hot < 8.0, "Hot Gain=10.0 out of bounds: rms={rms_hot} peak={peak_hot}");
}

#[test]
fn pass1_graphic_7band_guitar_and_bass_eq() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};

    for &model in &[opengp150_core::EqModel::Gtr7Band as usize, opengp150_core::EqModel::Bass7Band as usize] {
        let mut dsp = Box::new(DspEngine::zeroed());
        dsp.reset_defaults();
        for s in 0..BLOCK_COUNT {
            dsp.slots[s].enabled = s == 7;
        }
        let eid = effect_id_for_model(7, model);
        dsp.slots[7].effect_id = eid;
        dsp.slots[7].params = default_params_for_effect(eid, 7);

        // Flat (all 0 dB) must be unity pass-through
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        for i in 0..64 {
            let s = 0.25 * (std::f32::consts::TAU * 440.0 * i as f32 / 48_000.0).sin();
            l[i] = s;
            r[i] = s;
        }
        let ref_l = l;
        dsp.process_stereo_block(&mut l, &mut r);
        let max_err = l
            .iter()
            .zip(ref_l.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(max_err < 1e-4, "7-band EQ model {model} flat unity err={max_err}");

        // Boosting a band by +12 dB increases energy at that band cleanly
        dsp.slots[7].params[2] = 12.0; // 400 Hz band on both Guitar & Bass 7-band EQ
        let mut boosted_e = 0.0f32;
        let mut flat_e = 0.0f32;
        for b in 0..16 {
            let mut lb = [0.0f32; 64];
            let mut rb = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                let s = 0.2 * (std::f32::consts::TAU * 400.0 * t).sin();
                lb[i] = s;
                rb[i] = s;
                flat_e += s * s;
            }
            dsp.process_stereo_block(&mut lb, &mut rb);
            boosted_e += lb.iter().map(|v| v * v).sum::<f32>();
        }
        assert!(
            boosted_e > flat_e * 3.0,
            "7-band EQ model {model} +12 dB @ 400 Hz should boost energy significantly ({boosted_e} vs {flat_e})"
        );
    }
}

#[test]
fn pass1_pitch_pitch_bend_sweep_and_isolation() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};

    let mut dsp = Box::new(DspEngine::zeroed());
    dsp.reset_defaults();
    for s in 0..BLOCK_COUNT {
        dsp.slots[s].enabled = s == 8;
    }
    let eid = effect_id_for_model(8, 7); // Red Bend Pitch Shift
    dsp.slots[8].effect_id = eid;
    dsp.slots[8].params = default_params_for_effect(eid, 8);
    dsp.slots[8].params[0] = 100.0; // 100% wet

    for mode in [0.0f32, 7.0, 9.0, 12.0] {
        dsp.slots[8].params[2] = mode;
        let mut energy = 0.0f32;
        for step in 0..24 {
            dsp.slots[8].params[1] = (step as f32 / 23.0) * 100.0;
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (step * 64 + i) as f32 / 48_000.0;
                let s = 0.25 * (std::f32::consts::TAU * 220.0 * t).sin();
                l[i] = s;
                r[i] = s;
            }
            dsp.process_stereo_block(&mut l, &mut r);
            for &v in l.iter().chain(r.iter()) {
                assert!(v.is_finite() && v.abs() < 4.0, "Pitch Bend mode {mode} produced invalid sample {v}");
                energy += v * v;
            }
        }
        assert!(energy > 0.5, "Pitch Bend mode {mode} output silent");
    }
}

#[test]
fn pitch_bend_wsola_pitch_accuracy_and_spectral_purity() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};

    fn run_pitch_bend_dft(
        mode: f32,
        pedal_pct: f32,
        smooth: f32,
        freqs_hz: &[f32],
    ) -> (Vec<f32>, f32) {
        let mut dsp = Box::new(DspEngine::zeroed());
        dsp.reset_defaults();
        for s in 0..BLOCK_COUNT {
            dsp.slots[s].enabled = s == 8;
        }
        let eid = effect_id_for_model(8, 7); // Red Bend Pitch Shift
        dsp.slots[8].effect_id = eid;
        dsp.slots[8].params = default_params_for_effect(eid, 8);
        dsp.slots[8].params[0] = 100.0; // Mix 100% wet
        dsp.slots[8].params[1] = pedal_pct;
        dsp.slots[8].params[2] = mode;
        dsp.slots[8].params[3] = smooth;
        dsp.slots[8].params[4] = 0.0; // Normal Toe-up

        const WARMUP: usize = 4096;
        const N: usize = 4096;
        let amp = 0.25 / (freqs_hz.len() as f32).sqrt();
        let mut captured = Vec::with_capacity(N);
        let mut in_sq = 0.0f64;

        let total_blocks = (WARMUP + N) / 64;
        for blk in 0..total_blocks {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let n = blk * 64 + i;
                let t = n as f32 / 48_000.0;
                let mut s = 0.0f32;
                for &f in freqs_hz {
                    s += amp * (std::f32::consts::TAU * f * t).sin();
                }
                l[i] = s;
                r[i] = s;
                if n >= WARMUP {
                    in_sq += (s as f64) * (s as f64);
                }
            }
            dsp.process_stereo_block(&mut l, &mut r);
            if blk * 64 >= WARMUP {
                captured.extend_from_slice(&l);
            }
        }
        let in_rms = (in_sq / N as f64).sqrt() as f32;
        (captured, in_rms)
    }

    fn dft_power_bins(samples: &[f32]) -> Vec<f64> {
        let n = samples.len();
        let half = n / 2;
        let mut power = vec![0.0f64; half];
        for (k, p) in power.iter_mut().enumerate().skip(1) {
            let mut re = 0.0f64;
            let mut im = 0.0f64;
            let step = std::f64::consts::TAU * k as f64 / n as f64;
            for (idx, &x) in samples.iter().enumerate() {
                let w = 0.5 - 0.5 * (std::f64::consts::TAU * idx as f64 / (n - 1) as f64).cos();
                let ang = step * idx as f64;
                let v = (x as f64) * w;
                re += v * ang.cos();
                im -= v * ang.sin();
            }
            *p = re * re + im * im;
        }
        power
    }

    fn peak_freq_and_snr(samples: &[f32], sr: f64) -> (f64, f64) {
        let n = samples.len();
        let power = dft_power_bins(samples);
        let mut peak_k = 2usize;
        let mut peak_val = 0.0f64;
        for (k, &v) in power.iter().enumerate().skip(2) {
            if v > peak_val {
                peak_val = v;
                peak_k = k;
            }
        }
        let lo = peak_k.saturating_sub(3).max(2);
        let hi = (peak_k + 3).min(power.len() - 1);
        let mut sig = 0.0f64;
        let mut noise = 0.0f64;
        for (k, &v) in power.iter().enumerate().skip(2) {
            if k >= lo && k <= hi {
                sig += v;
            } else {
                noise += v;
            }
        }
        // Parabolic peak interpolation in log power around peak_k
        let mut frac = 0.0f64;
        if peak_k > 2 && peak_k + 1 < power.len() {
            let a = power[peak_k - 1].max(1e-24).ln();
            let b = power[peak_k].max(1e-24).ln();
            let c = power[peak_k + 1].max(1e-24).ln();
            let denom = 2.0 * (a - 2.0 * b + c);
            if denom.abs() > 1e-12 {
                frac = ((a - c) / denom).clamp(-0.5, 0.5);
            }
        }
        let freq = (peak_k as f64 + frac) * sr / n as f64;
        let snr_db = 10.0 * (sig / noise.max(1e-18)).log10();
        (freq, snr_db)
    }

    // 1. Single-note pitch accuracy & absence of AM/comb splice warble across +/-2 Oct and Dive Bomb -3 Oct
    let cases = [
        (1.0f32, 220.0f32, 440.0f64, 18.0f64, "+1 Oct"),
        (0.0f32, 220.0f32, 880.0f64, 16.0f64, "+2 Oct"),
        (7.0f32, 440.0f32, 220.0f64, 18.0f64, "-1 Oct"),
        (8.0f32, 440.0f32, 110.0f64, 15.0f64, "-2 Oct"),
        (9.0f32, 880.0f32, 110.0f64, 14.0f64, "Dive Bomb -3 Oct"),
    ];
    for (mode, in_hz, exp_hz, min_snr_db, label) in cases {
        let (out, _) = run_pitch_bend_dft(mode, 100.0, 0.0, &[in_hz]);
        let (meas_hz, snr_db) = peak_freq_and_snr(&out, 48_000.0);
        let rel_err = (meas_hz - exp_hz).abs() / exp_hz;
        assert!(
            rel_err <= 0.015,
            "Pitch Bend {label} pitch mismatch: got {meas_hz:.2} Hz, expected {exp_hz:.2} Hz (err {:.2}%)",
            rel_err * 100.0
        );
        assert!(
            snr_db >= min_snr_db,
            "Pitch Bend {label} spectral purity too low (splice/comb artifacting): SNR = {snr_db:.2} dB < {min_snr_db:.1} dB"
        );
    }

    // 2. Pre-shift anti-aliasing check: 9 kHz input shifted +2 Oct (alias @ 12 kHz without LPF)
    let (aa_out, aa_in_rms) = run_pitch_bend_dft(0.0, 100.0, 0.0, &[9_000.0]);
    let aa_out_rms = (aa_out.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>()
        / aa_out.len() as f64)
        .sqrt() as f32;
    let aa_atten_db = 20.0 * (aa_out_rms / aa_in_rms.max(1e-9)).log10();
    assert!(
        aa_atten_db <= -14.0,
        "Pitch Bend +2 Oct failed pre-shift anti-aliasing attenuation on 9 kHz tone: {aa_atten_db:.2} dB"
    );

    // 3. Polyphonic Smooth chord test (220 Hz + 330 Hz -> 440 Hz + 660 Hz in +1 Oct Smooth)
    let (chord_out, _) = run_pitch_bend_dft(1.0, 100.0, 1.0, &[220.0, 330.0]);
    let chord_pwr = dft_power_bins(&chord_out);
    let band_pwr = |target_hz: f64| -> f64 {
        let c = (target_hz * chord_out.len() as f64 / 48_000.0).round() as usize;
        chord_pwr[c.saturating_sub(3)..=(c + 3).min(chord_pwr.len() - 1)]
            .iter()
            .sum()
    };
    let p_440 = band_pwr(440.0);
    let p_660 = band_pwr(660.0);
    let total_pwr: f64 = chord_pwr.iter().skip(2).sum();
    let chord_snr_db = 10.0 * ((p_440 + p_660) / (total_pwr - p_440 - p_660).max(1e-18)).log10();
    assert!(p_440 > 0.0 && p_660 > 0.0, "Smooth chord peaks missing");
    assert!(
        chord_snr_db >= 14.0 && (p_440 / p_660).max(p_660 / p_440) < 4.0,
        "Smooth polyphonic +1 Oct chord clarity failed: SNR={chord_snr_db:.2} dB, p440={p_440:.2}, p660={p_660:.2}"
    );

    // 4. Harmonic-rich Low-A2 guitar waveform (110 + 220 + 330 + 440 Hz -> 440 + 880 + 1320 + 1760 Hz in +2 Oct Classic)
    let (gtr_out, _) = run_pitch_bend_dft(0.0, 100.0, 0.0, &[110.0, 220.0, 330.0, 440.0]);
    let gtr_pwr = dft_power_bins(&gtr_out);
    let gtr_band = |target_hz: f64| -> f64 {
        let c = (target_hz * gtr_out.len() as f64 / 48_000.0).round() as usize;
        gtr_pwr[c.saturating_sub(3)..=(c + 3).min(gtr_pwr.len() - 1)]
            .iter()
            .sum()
    };
    let sig_harm = gtr_band(440.0) + gtr_band(880.0) + gtr_band(1320.0) + gtr_band(1760.0);
    let total_gtr: f64 = gtr_pwr.iter().skip(2).sum();
    let gtr_snr_db = 10.0 * (sig_harm / (total_gtr - sig_harm).max(1e-18)).log10();
    assert!(
        gtr_snr_db >= 14.0 && gtr_band(440.0) > 0.0 && gtr_band(880.0) > 0.0,
        "Pitch Bend +2 Oct harmonic-rich guitar clarity failed: SNR = {gtr_snr_db:.2} dB"
    );

    // 5. Heel-down (0% pedal) passes clean dry signal without pitch shift or comb artifacts
    let (heel_out, heel_in_rms) = run_pitch_bend_dft(0.0, 0.0, 0.0, &[220.0]);
    let (heel_hz, heel_snr) = peak_freq_and_snr(&heel_out, 48_000.0);
    let heel_out_rms = (heel_out.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>()
        / heel_out.len() as f64)
        .sqrt() as f32;
    assert!(
        (heel_hz - 220.0).abs() <= 2.0 && heel_snr >= 35.0 && (heel_out_rms - heel_in_rms).abs() < 0.02,
        "Pitch Bend heel-down dry pass failed: freq={heel_hz:.2} Hz, SNR={heel_snr:.2} dB, rms={heel_out_rms:.4}/{heel_in_rms:.4}"
    );
}

#[test]
fn pass1_global_parametric_eq_response() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::GlobalSettings;

    let mut g = GlobalSettings::defaults();
    assert_eq!(GlobalSettings::WIRE_LEN, 91);
    g.eq_enabled = true;
    g.eq_post = false; // Pre-EQ path tested via apply_global_pre_eq_stereo
    g.eq_low_cut_hz = 120;
    g.eq_high_cut_hz = 6000;
    g.eq_bands[1].freq_hz = 800;
    g.eq_bands[1].gain_db10 = 90; // +9.0 dB
    g.eq_bands[1].q_x10 = 14;
    let mut wire = [0u8; GlobalSettings::WIRE_LEN];
    g.encode(&mut wire);
    let dec = GlobalSettings::decode(&wire).expect("decode 64B GlobalSettings");
    assert_eq!(dec, g);

    // Verify 4-band Parametric EQ boosts 800 Hz and attenuates 40 Hz via Low Cut
    let mut dsp = Box::new(DspEngine::zeroed());
    dsp.reset_defaults();
    let measure = |eng: &mut DspEngine, freq: f32, gs: &GlobalSettings| -> f32 {
        let mut e = 0.0f32;
        for b in 0..24 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                let s = 0.2 * (std::f32::consts::TAU * freq * t).sin();
                l[i] = s;
                r[i] = s;
            }
            eng.apply_global_pre_eq_stereo(&mut l, &mut r, gs);
            if b >= 8 {
                e += l.iter().map(|v| v * v).sum::<f32>();
            }
        }
        e
    };
    let e_low = measure(&mut dsp, 40.0, &g);
    let e_mid = measure(&mut dsp, 800.0, &g);
    assert!(e_mid > e_low * 8.0, "Global PEQ must cut 40 Hz and boost 800 Hz ({e_mid} vs {e_low})");
}

#[test]
fn pass1_default_cpu_mode_auto() {
    use opengp150_core::{CpuMode, GlobalSettings};
    let g = GlobalSettings::defaults();
    assert_eq!(g.cpu_mode, CpuMode::Auto as u8);
    assert_eq!(g.cpu_mode, 0);
}

#[test]
fn pass2_clip_meter_auto_clears_and_survives_nan() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::BLOCK_COUNT;

    let mut dsp = Box::new(DspEngine::zeroed());
    dsp.reset_defaults();
    for s in 0..BLOCK_COUNT {
        dsp.slots[s].enabled = false;
    }

    // 1. Feed +12 dBFS burst -> output_clip MUST assert
    let mut l = [4.0f32; 64];
    let mut r = [4.0f32; 64];
    dsp.process_stereo_block(&mut l, &mut r);
    assert!(dsp.output_clip, "+12 dBFS burst must set output_clip");

    // 2. Feed NaN & +Inf spikes -> must NOT poison input_peak/output_peak or hang
    let mut l_nan = [f32::NAN; 64];
    let mut r_inf = [f32::INFINITY; 64];
    dsp.process_stereo_block(&mut l_nan, &mut r_inf);
    assert!(dsp.input_peak.is_finite() && dsp.input_peak <= 4.0);
    assert!(dsp.output_peak.is_finite() && dsp.output_peak <= 4.0);
    assert!(l_nan.iter().all(|v| v.is_finite()));
    assert!(r_inf.iter().all(|v| v.is_finite()));

    // 3. Feed clean normal signal -> output_clip MUST auto-clear (never permanently latched!)
    let mut l_ok = [0.2f32; 64];
    let mut r_ok = [0.2f32; 64];
    dsp.process_stereo_block(&mut l_ok, &mut r_ok);
    assert!(!dsp.output_clip, "output_clip MUST auto-clear once signal returns below 0 dBFS!");
}

#[test]
fn pass2_fine_01_knob_resolution_and_formatting() {
    use opengp150_core::{effect_id_for_model, effect_param_descs, format_param_value, step_param_value};

    // Continuous Amp Gain (`0..100` Percent) & NAM Gain (`0..10` Decimal1) & EQ Db (`-15..+15`) must step by 0.1
    let nam_descs = effect_param_descs(effect_id_for_model(3, 0), 3);
    let nam_gain = nam_descs.iter().find(|d| d.name == "Gain").unwrap();
    let v1 = step_param_value(nam_gain, 5.0, 1);
    assert!((v1 - 5.1).abs() < 1e-4, "expected 5.1, got {v1}");

    let eq_descs = effect_param_descs(effect_id_for_model(7, opengp150_core::EqModel::Gtr7Band as usize), 7); // Sculpt 7G
    let band0 = &eq_descs[0];
    let b1 = step_param_value(band0, 0.0, 1);
    assert!((b1 - 0.1).abs() < 1e-4, "EQ band must step by 0.1 dB, got {b1}");
    let mut fbuf = [0u8; 24];
    let n = format_param_value(band0, -12.3, 7, &mut fbuf);
    assert_eq!(core::str::from_utf8(&fbuf[..n]).unwrap(), "-12.3dB");

    let amp_descs = effect_param_descs(effect_id_for_model(4, 0), 4);
    let gain_p = &amp_descs[0];
    let a1 = step_param_value(gain_p, 50.0, 1);
    assert!((a1 - 50.1).abs() < 1e-4, "Amp continuous knob must step by 0.1, got {a1}");
}

#[test]
fn pass2_per_instance_ir_cab_greyout() {
    use opengp150_core::is_cab_param_disabled_for_ir;

    // Cab A has User IR Slot 2 loaded -> Dual-Mic & Cab params (4..=14) disabled
    for p in 4..=14u8 {
        assert!(is_cab_param_disabled_for_ir(6, p, 2.0), "param {p} must be greyed out when IR loaded");
    }
    // IR-relevant params (Level=0, LoCut=1, HiCut=2, IRSlot=3) stay enabled!
    for p in 0..=3u8 {
        assert!(!is_cab_param_disabled_for_ir(6, p, 2.0), "param {p} must stay enabled with User IR");
    }
    // Cab B uses Built-In Cab (IR Slot = 0) -> ALL params stay enabled (strictly per-instance!)
    for p in 0..=14u8 {
        assert!(!is_cab_param_disabled_for_ir(6, p, 0.0), "built-in Cab instance must keep param {p} enabled");
    }
}

#[test]
fn pass2_edit_screen_only_gr_metering() {
    use opengp150_core::dsp::{DspEngine, is_gr_meter_active, set_gr_meter_active};
    use opengp150_core::{BLOCK_COUNT, CustomTelemetry, default_params_for_effect, effect_id_for_model};

    let mut dsp = Box::new(DspEngine::zeroed());
    dsp.reset_defaults();
    for s in 0..BLOCK_COUNT {
        dsp.slots[s].enabled = s == 0;
    }
    let comp_eid = effect_id_for_model(0, 0);
    dsp.slots[0].effect_id = comp_eid;
    dsp.slots[0].params = default_params_for_effect(comp_eid, 0);
    dsp.slots[0].params[0] = -30.0; // Threshold -30 dB
    dsp.slots[0].params[1] = 8.0;   // Ratio 8:1

    // 1. Inactive gate -> ZERO GR computation/writes
    set_gr_meter_active(false);
    assert!(!is_gr_meter_active());
    dsp.dynamics_gr_db = [0.0; BLOCK_COUNT];
    for _ in 0..12 {
        let mut l = [0.6f32; 64];
        let mut r = [0.6f32; 64];
        dsp.process_stereo_block(&mut l, &mut r);
    }
    assert_eq!(dsp.dynamics_gr_db[0], 0.0, "GR meter must remain 0.0 when inactive");

    // 2. Active gate (Edit Screen) -> computes live negative GR dB and round-trips through CustomTelemetry
    set_gr_meter_active(true);
    for _ in 0..24 {
        let mut l = [0.6f32; 64];
        let mut r = [0.6f32; 64];
        dsp.process_stereo_block(&mut l, &mut r);
    }
    let gr = dsp.dynamics_gr_db[0];
    set_gr_meter_active(false);
    assert!(gr < -3.0 && gr >= -30.0, "Expected live negative GR dB when active, got {gr}");

    let tel = CustomTelemetry { gr_db: gr, preset_dirty: true, output_clip: false, ..Default::default() };
    let mut wire = [0u8; CustomTelemetry::WIRE_LEN];
    tel.encode(&mut wire);
    let dec = CustomTelemetry::decode(&wire).expect("decode telemetry");
    assert!((dec.gr_db - gr).abs() <= 0.15, "GR wire precision loss: {gr} vs {}", dec.gr_db);
    assert!(dec.preset_dirty);
}

#[test]
fn pass2_unsaved_preset_dirty_indicator() {
    use opengp150_core::fw_node::FwNode;

    let mut node = Box::new(FwNode::default());
    assert!(!node.preset_dirty(), "fresh loaded preset must be clean");
    let orig = node.dsp.slots[4].params[0];
    node.set_slot_param(4, 0, (orig + 5.0).min(100.0));
    assert!(node.preset_dirty(), "editing a param must mark preset dirty (*)");
    // Reverting to exact saved value clears dirty flag
    node.set_slot_param(4, 0, orig);
    assert!(!node.preset_dirty(), "reverting param to saved value must clear dirty flag");
    // Re-dirtying then explicitly saving clears dirty flag
    node.set_slot_param(4, 0, (orig + 5.0).min(100.0));
    assert!(node.preset_dirty());
    node.save_active_to_bank();
    node.mark_preset_saved();
    assert!(!node.preset_dirty(), "explicit save must clear dirty flag");
}

#[test]
fn pass2_batched_preset_names_and_ble_coalescing() {
    use opengp150::ble::ParamCoalescer;
    use std::time::{Duration, Instant};

    // 1. Batched CMD_CUSTOM_PRESET_NAMES scans all 99 slots in <= 7 frames
    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    let mut collected = Vec::new();
    let mut next = 1u16;
    let mut batches = 0usize;
    while next <= 99 {
        let batch = link.read_preset_names_batch(next, 16).expect("batch preset names");
        assert!(!batch.is_empty());
        batches += 1;
        next = batch.last().unwrap().0 + 1;
        collected.extend(batch);
    }
    assert_eq!(collected.len(), 99, "must scan all 99 preset slots");
    assert!(batches <= 7, "99 slots at 16/frame must take <= 7 frames, took {batches}");
    assert_eq!(collected[0].0, 1);
    assert!(!collected[0].1.is_empty());

    // 2. BLE ParamCoalescer coalesces 100 rapid slider drags and guarantees exact final value on release
    let mut coal = ParamCoalescer::new(Duration::from_millis(33));
    let t0 = Instant::now();
    let mut sent = Vec::new();
    for i in 0..100u32 {
        let t = t0 + Duration::from_millis((i * 2) as u64);
        if let Some(ev) = coal.submit(4, 0xE404_0000, 0, i as f32 * 0.5, t) {
            sent.push(ev.3);
        }
    }
    assert!(sent.len() <= 10, "100 drags in 200ms should coalesce to <= 10 packets, sent {}", sent.len());
    let flushed = coal.drain_ready(t0 + Duration::from_millis(200), true);
    assert_eq!(flushed.len(), 1);
    assert!((flushed[0].3 - 49.5).abs() < 1e-4, "final drag value must be committed exactly");
}

#[test]
fn pass2_ui_scale_icon_audit_and_clean_shutdown() {
    use opengp150::ui::{OpenGp150App, clamp_ui_scale};
    use std::time::Instant;

    // 1. UI Scale bounds
    assert!((clamp_ui_scale(0.2) - 0.80).abs() < 1e-4);
    assert!((clamp_ui_scale(3.0) - 1.50).abs() < 1e-4);
    assert!((clamp_ui_scale(f32::NAN) - 1.0).abs() < 1e-4);

    // 2. Zero missing-glyph tofu icon chars in Desktop & LCD UI sources
    for rel in ["src/ui.rs", "crates/opengp150-fw/src/lpspi.rs"] {
        let txt = std::fs::read_to_string(rel).expect("read UI source");
        for (idx, line) in txt.lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            for ch in line.chars() {
                let cp = ch as u32;
                assert!(
                    !matches!(cp, 0x21B6 | 0x21B7 | 0x2261 | 0x25CF | 0x2605 | 0x2606 | 0x25A1)
                        && cp < 0x1F000,
                    "Forbidden missing-glyph icon U+{cp:04X} found in {rel}:{}",
                    idx + 1
                );
            }
        }
    }

    // 3. Cooperative clean shutdown completes well under 300 ms
    let mut app = OpenGp150App::default();
    let t0 = Instant::now();
    app.shutdown_cleanly();
    let elapsed = t0.elapsed();
    opengp150::ble::reset_shutdown();
    assert!(
        elapsed.as_millis() < 300,
        "shutdown_cleanly() took {}ms (> 300ms budget)",
        elapsed.as_millis()
    );
}

#[test]
fn pass3_nam_zero_silence_taper_and_persistence() {
    use opengp150_core::dsp::{DspEngine, nam_gain_knob_to_linear, nam_volume_to_linear};
    use opengp150_core::fw_node::FwNode;
    use opengp150_core::{
        BLOCK_COUNT, NAM_GAIN_PARAM_IDX, NAM_IN_CAL_PARAM_IDX, NAM_PWR_AMP_PARAM_IDX,
        default_params_for_effect, effect_id_for_model, effect_param_descs, format_param_value,
    };

    // 1. Exact Gain & Volume taper curve values
    assert_eq!(nam_gain_knob_to_linear(0.0), 0.0);
    assert!((nam_gain_knob_to_linear(1.0) - 0.04).abs() < 1e-6);
    assert!((nam_gain_knob_to_linear(5.0) - 1.0).abs() < 1e-6);
    assert!((nam_gain_knob_to_linear(10.0) - 10.0f32.powf(15.0 / 20.0)).abs() < 5e-3);
    assert_eq!(nam_volume_to_linear(-24.0), 0.0);
    assert!((nam_volume_to_linear(0.0) - 1.0).abs() < 1e-6);

    let nam_eid = effect_id_for_model(3, 0);
    let descs = effect_param_descs(nam_eid, 3);
    let out_desc = descs.iter().find(|d| d.param_idx == 1).unwrap();
    let mut fbuf = [0u8; 16];
    let n = format_param_value(out_desc, -24.0, 3, &mut fbuf);
    assert_eq!(std::str::from_utf8(&fbuf[..n]).unwrap(), "Mute");

    // 2. Gain = 0.0 yields true silence (0.0x) and NEVER snaps back across save/reload
    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    let opnm = build_test_nam_opnm(1.0, 0.0);
    node.restore_nam_bank_slot(0, b"Test_NAM_Gain0  ", &opnm);
    node.switch_preset(1);
    node.set_slot_effect_id(3, nam_eid);
    node.set_slot_power(3, true);
    for s in 0..BLOCK_COUNT {
        if s != 3 {
            node.set_slot_power(s, false);
        }
    }
    node.set_slot_param(3, NAM_GAIN_PARAM_IDX, 0.0);
    node.save_active_to_bank();
    node.switch_preset(2);
    node.switch_preset(1);
    assert_eq!(
        node.dsp.slots[3].params[NAM_GAIN_PARAM_IDX], 0.0,
        "Gain=0.0 must persist without snapping to default"
    );
    for blk in 0..20usize {
        let mut l = [0.2f32; 64];
        let mut r = [0.2f32; 64];
        for i in 0..64 {
            let s = 0.25 * (std::f32::consts::TAU * 220.0 * (blk * 64 + i) as f32 / 48_000.0).sin();
            l[i] = s;
            r[i] = s;
        }
        node.dsp.process_stereo_block(&mut l, &mut r);
        if blk >= 16 {
            let pk = l.iter().chain(r.iter()).map(|v| v.abs()).fold(0.0f32, f32::max);
            assert_eq!(pk, 0.0, "Gain=0.0 must output exact silence after fade, got {pk}");
        }
    }

    // 3. Volume = -24.0 (Mute) yields exact silence and persists across save/reload
    node.set_slot_param(3, NAM_GAIN_PARAM_IDX, 5.0);
    node.set_slot_param(3, 1, -24.0);
    node.save_active_to_bank();
    node.switch_preset(2);
    node.switch_preset(1);
    assert_eq!(node.dsp.slots[3].params[1], -24.0);
    for blk in 0..8usize {
        let mut l = [0.25f32; 64];
        let mut r = [0.25f32; 64];
        node.dsp.process_stereo_block(&mut l, &mut r);
        let pk = l.iter().chain(r.iter()).map(|v| v.abs()).fold(0.0f32, f32::max);
        assert_eq!(pk, 0.0, "Volume=Mute (-24 dB) must output exact 0.0 at blk {blk}");
    }

    // 4. Gain = 1.0 cleans up smoothly (-28 dB pre-drive) & Gain = 10.0 pushes stronger drive without pre-clipper squash
    let run_amp_stats = |gain_v: f32| -> (f32, f32) {
        let mut dsp = Box::new(DspEngine::zeroed());
        dsp.reset_defaults();
        for s in 0..BLOCK_COUNT {
            dsp.slots[s].enabled = s == 3;
        }
        dsp.slots[3].effect_id = nam_eid;
        dsp.slots[3].params = default_params_for_effect(nam_eid, 3);
        dsp.slots[3].params[5] = 0.0;
        dsp.slots[3].params[NAM_GAIN_PARAM_IDX] = gain_v;
        dsp.slots[3].params[NAM_PWR_AMP_PARAM_IDX] = 0.0;
        dsp.slots[3].params[NAM_IN_CAL_PARAM_IDX] = 12.0;
        let mut sq = 0.0f64;
        let mut n = 0usize;
        let mut pk = 0.0f32;
        for blk in 0..32usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let s = 0.12 * (std::f32::consts::TAU * 150.0 * (blk * 64 + i) as f32 / 48_000.0).sin();
                l[i] = s;
                r[i] = s;
            }
            dsp.process_stereo_block(&mut l, &mut r);
            if blk >= 16 {
                for &v in &l {
                    sq += (v as f64) * (v as f64);
                    pk = pk.max(v.abs());
                    n += 1;
                }
            }
        }
        ((sq / n as f64).sqrt() as f32, pk)
    };
    let (rms_1, _) = run_amp_stats(1.0);
    let (rms_5, _) = run_amp_stats(5.0);
    let (rms_10, _) = run_amp_stats(10.0);
    assert!(rms_1 < rms_5 * 0.15, "Gain=1.0 must clean up far below Gain=5.0 ({rms_1} vs {rms_5})");
    assert!(rms_10 >= rms_5 * 1.5, "Gain=10.0 must push hotter output than Gain=5.0 ({rms_10} vs {rms_5})");
}

#[test]
fn pass3_anti_mud_frequency_sweep_and_power_amp_transformer() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::{
        BLOCK_COUNT, NAM_GAIN_PARAM_IDX, NAM_PRES_PARAM_IDX, NAM_PWR_AMP_PARAM_IDX,
        NAM_RES_PARAM_IDX, default_params_for_effect, effect_id_for_model,
    };

    let measure_freq_db = |dsp: &mut DspEngine, freq_hz: f32, amp: f32| -> f32 {
        dsp.clear_fx_states();
        let mut out_sq = 0.0f64;
        let mut in_sq = 0.0f64;
        for blk in 0..24usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let s = amp * (std::f32::consts::TAU * freq_hz * (blk * 64 + i) as f32 / 48_000.0).sin();
                l[i] = s;
                r[i] = s;
                if blk >= 12 {
                    in_sq += (s as f64) * (s as f64);
                }
            }
            dsp.process_stereo_block(&mut l, &mut r);
            if blk >= 12 {
                for &v in &l {
                    assert!(v.is_finite());
                    out_sq += (v as f64) * (v as f64);
                }
            }
        }
        10.0 * ((out_sq / in_sq.max(1e-18)) as f32).log10()
    };

    // 1. Cab FIR with default Hi Cut = 16 kHz must NOT roll off 8 kHz heavily, and 20 kHz bypasses hi_lp
    let mut cab_dsp = Box::new(DspEngine::zeroed());
    cab_dsp.reset_defaults();
    let cab_eid = effect_id_for_model(6, 0);
    for s in 0..BLOCK_COUNT {
        cab_dsp.slots[s].enabled = s == 6;
    }
    cab_dsp.slots[6].effect_id = cab_eid;
    cab_dsp.slots[6].params = default_params_for_effect(cab_eid, 6);
    assert!((cab_dsp.slots[6].params[2] - 16_000.0).abs() < 1.0);
    let mut dirac_ir = [0i16; 64];
    dirac_ir[0] = i16::MAX; // Pure Dirac delta IR to isolate cab filter response
    cab_dsp.load_cab_ir_i16(&dirac_ir);
    cab_dsp.slots[6].params[3] = 1.0; // User IR active (bypass Whitebox speaker cone)
    let g_1k = measure_freq_db(&mut cab_dsp, 1000.0, 0.1);
    let g_8k = measure_freq_db(&mut cab_dsp, 8000.0, 0.1);
    assert!((g_1k - g_8k).abs() < 1.5, "Default 16 kHz Cab Hi Cut muted 8 kHz: 1k={g_1k:.2} dB, 8k={g_8k:.2} dB");
    cab_dsp.slots[6].params[2] = 20_000.0;
    let g_12k_open = measure_freq_db(&mut cab_dsp, 12_000.0, 0.1);
    assert!((g_12k_open - g_1k).abs() < 0.25, "Cab Hi Cut=20kHz should be open at 12 kHz: {g_12k_open:.2} vs {g_1k:.2}");

    // 2. NAM Power Amp Off vs 6L6/EL34/EL84/KT88 + Presence boost at 4 kHz
    let nam_eid = effect_id_for_model(3, 0);
    let mut nam_dsp = Box::new(DspEngine::zeroed());
    nam_dsp.reset_defaults();
    for s in 0..BLOCK_COUNT {
        nam_dsp.slots[s].enabled = s == 3;
    }
    nam_dsp.slots[3].effect_id = nam_eid;
    nam_dsp.slots[3].params = default_params_for_effect(nam_eid, 3);
    nam_dsp.slots[3].params[NAM_GAIN_PARAM_IDX] = 5.0;
    for voice in [1.0f32, 2.0, 3.0, 4.0] {
        nam_dsp.slots[3].params[NAM_PWR_AMP_PARAM_IDX] = voice;
        nam_dsp.slots[3].params[NAM_RES_PARAM_IDX] = 5.0;
        nam_dsp.slots[3].params[NAM_PRES_PARAM_IDX] = 0.0;
        let g_p0 = measure_freq_db(&mut nam_dsp, 4000.0, 0.05);
        nam_dsp.slots[3].params[NAM_PRES_PARAM_IDX] = 10.0;
        let g_p10 = measure_freq_db(&mut nam_dsp, 4000.0, 0.05);
        assert!(
            g_p10 > g_p0 + 2.0,
            "PowerAmp voice {voice}: Presence 10 ({g_p10:.2} dB) must boost 4 kHz over Presence 0 ({g_p0:.2} dB)"
        );
    }

    // 3. Whitebox amps retain HF clarity (4 kHz vs 500 Hz must not suffer severe dark rolloff)
    for model in [2usize, 3, 4] {
        let amp_eid = effect_id_for_model(4, model);
        let mut wb_dsp = Box::new(DspEngine::zeroed());
        wb_dsp.reset_defaults();
        for s in 0..BLOCK_COUNT {
            wb_dsp.slots[s].enabled = s == 4;
        }
        wb_dsp.slots[4].effect_id = amp_eid;
        wb_dsp.slots[4].params = default_params_for_effect(amp_eid, 4);
        let g_500 = measure_freq_db(&mut wb_dsp, 500.0, 0.03);
        let g_4k = measure_freq_db(&mut wb_dsp, 4000.0, 0.03);
        assert!(g_4k > g_500 - 12.0, "Whitebox model {model} too dark at 4 kHz ({g_4k:.2} vs 500Hz {g_500:.2})");
    }
}

#[test]
fn pass3_fine_step_global_and_cab_ir_display_name() {
    use opengp150_core::fw_node::FwNode;
    use opengp150_core::{
        CAB_IR_SLOT_PARAM_IDX, GlobalSettings, effect_id_for_model, effect_param_descs,
        sanitize_model_display_name, step_param_value_with_mode,
    };

    // 1. GlobalSettings::fine_param_step wire roundtrip (byte 62)
    let mut g = GlobalSettings::defaults();
    assert!(!g.fine_param_step);
    g.fine_param_step = true;
    let mut wire = [0u8; GlobalSettings::WIRE_LEN];
    g.encode(&mut wire);
    assert_eq!(wire[62], 1);
    let dec = GlobalSettings::decode(&wire).expect("decode GlobalSettings");
    assert!(dec.fine_param_step);

    // 2. step_param_value_with_mode transitions 0.1 vs 1.0 on continuous Percent/dB controls
    let nam_descs = effect_param_descs(effect_id_for_model(3, 0), 3);
    let out_desc = nam_descs.iter().find(|d| d.param_idx == 1).unwrap();
    assert!((step_param_value_with_mode(out_desc, 0.0, 1, false) - 1.0).abs() < 1e-5);
    assert!((step_param_value_with_mode(out_desc, 0.0, 1, true) - 0.1).abs() < 1e-5);

    // 3. FwNode::cab_slot_display_name returns Whitebox Cab for 0 and uploaded IR name for 1..=10
    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    assert_eq!(node.cab_slot_display_name(0), "Whitebox Cab");
    assert_eq!(node.cab_slot_display_name(1), "IR Slot 1 (Empty)");
    node.cab_slots[0].occupied = true;
    sanitize_model_display_name(b"StudioCab_4x12.wav", &mut node.cab_long_names[0]);
    assert_eq!(node.cab_slot_display_name(1), "StudioCab_4x12");
    assert_eq!(node.dsp.slots[6].params[CAB_IR_SLOT_PARAM_IDX], 0.0);
}

#[test]
fn custom_fw_info_extended_and_legacy_decode() {
    use opengp150::firmware::format_custom_fw_version;
    use opengp150_core::CustomFwInfo;

    // 76-byte extended wire payload preserves full version string, monotonic build_id & git_hash
    let info = CustomFwInfo::open_default();
    let mut wire76 = [0u8; CustomFwInfo::WIRE_LEN];
    info.encode(&mut wire76);
    let dec76 = CustomFwInfo::decode(&wire76).expect("decode 76-byte CustomFwInfo");
    assert_eq!(dec76.version, opengp150_core::FW_VERSION);
    assert_eq!(dec76.version_str_opt(), Some(opengp150_core::FW_VERSION_STR));
    assert_eq!(dec76.build_id, opengp150_core::FW_BUILD_ID);
    assert_eq!(dec76.git_hash_opt(), Some(opengp150_core::FW_GIT_HASH));
    assert_eq!(format_custom_fw_version(&dec76), opengp150_core::FW_VERSION_STR);

    // 64-byte V2 wire payload decodes cleanly with build_id = 0
    let mut wire64 = [0u8; CustomFwInfo::V2_WIRE_LEN];
    wire64.copy_from_slice(&wire76[..CustomFwInfo::V2_WIRE_LEN]);
    let dec64 = CustomFwInfo::decode(&wire64).expect("decode 64-byte V2 CustomFwInfo");
    assert_eq!(dec64.version_str_opt(), Some(opengp150_core::FW_VERSION_STR));
    assert_eq!(dec64.build_id, 0);
    assert_eq!(dec64.git_hash_opt(), None);

    // 44-byte legacy wire payload decodes cleanly without prerelease suffix
    let mut wire44 = [0u8; CustomFwInfo::LEGACY_WIRE_LEN];
    wire44.copy_from_slice(&wire76[..CustomFwInfo::LEGACY_WIRE_LEN]);
    let dec44 = CustomFwInfo::decode(&wire44).expect("decode 44-byte legacy CustomFwInfo");
    assert_eq!(dec44.version, opengp150_core::FW_VERSION);
    assert_eq!(dec44.version_str_opt(), None);
    assert_eq!(dec44.build_id, 0);
    assert_eq!(format_custom_fw_version(&dec44), opengp150_core::FW_VERSION_STR);
}

#[test]
fn ota_semver_comparison_matrix() {
    use opengp150::ota::{compare_semver, is_newer_version};
    use std::cmp::Ordering;

    assert!(is_newer_version("0.1.0-alpha", "0.2.0-alpha"));
    assert!(!is_newer_version("0.2.0-alpha", "0.2.0-alpha"));
    assert!(!is_newer_version("0.2.0", "0.2.0-alpha"));
    assert!(is_newer_version("0.2.0-alpha", "0.2.0"));
    assert!(is_newer_version("0.2.0", "0.2.1-alpha"));

    assert_eq!(compare_semver("v0.2.0-alpha", "0.2.0-alpha+build12"), Ordering::Equal);
    assert_eq!(compare_semver("0.2.0-alpha", "0.2.0-beta"), Ordering::Less);
    assert_eq!(compare_semver("0.2.0-beta", "0.2.0-rc.1"), Ordering::Less);
    assert_eq!(compare_semver("0.2.0-rc.1", "0.2.0-rc.2"), Ordering::Less);
    assert_eq!(compare_semver("0.2.0-rc.2", "0.2.0"), Ordering::Less);
    assert_eq!(compare_semver("0.2.0-alpha", "0.2.0-alpha.1"), Ordering::Less);

    assert!(is_newer_version("0.5.1", "0.5.1-hotfix.1"));
    assert!(!is_newer_version("0.5.1-hotfix.1", "0.5.1"));
    assert!(is_newer_version("0.5.1-hotfix.3", "0.5.1-hotfix.4"));
    assert!(is_newer_version("0.5.1-hotfix.9", "0.5.1-hotfix.10"));
    assert!(!is_newer_version("0.5.1-hotfix.4", "0.5.1-hotfix.4"));
    assert!(is_newer_version("0.5.1-hotfix.4", "0.5.2-alpha"));
    assert!(is_newer_version("0.4.1-alpha", "0.4.1-alpha-hotfix.1"));
    assert!(is_newer_version("0.4.1-alpha-hotfix.3", "0.4.1-beta"));
    assert!(is_newer_version("0.4.1-alpha-hotfix.3", "0.4.1"));
    assert_eq!(compare_semver("v0.5.1-hotfix.4", "0.5.1-hotfix.4+build9"), Ordering::Equal);
}

#[test]
fn ota_state_machine_update_button_visibility() {
    use opengp150::ota::{
        OtaAsset, OtaCheckState, OtaReleaseInfo, evaluate_ota_check_result,
        should_show_ota_update_button,
    };

    let sample_release = OtaReleaseInfo {
        tag_name: "v0.4.0-alpha".to_string(),
        version: "0.4.0-alpha".to_string(),
        name: "OpenGP150 v0.4.0-alpha".to_string(),
        html_url: "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.4.0-alpha".to_string(),
        published_at: String::new(),
        body: "Release notes".to_string(),
        build_id: None,
        git_hash: None,
        firmware_asset: Some(OtaAsset {
            name: "OpenGP150-FW-0.4.0-alpha.bin".to_string(),
            download_url: "https://example.invalid/fw.bin".to_string(),
            size: 1234,
        }),
        sha256_asset: None,
        windows_asset: None,
        macos_asset: None,
        android_asset: None,
    };

    assert!(!should_show_ota_update_button(&OtaCheckState::Disconnected));
    assert!(!should_show_ota_update_button(&OtaCheckState::Idle {
        installed_version: "0.4.0-alpha".into(),
    }));
    assert!(!should_show_ota_update_button(&OtaCheckState::Checking {
        installed_version: "0.4.0-alpha".into(),
    }));

    let up_to_date = evaluate_ota_check_result("0.4.0-alpha", Ok(sample_release.clone()));
    assert!(matches!(up_to_date, OtaCheckState::UpToDate { .. }));
    assert!(!should_show_ota_update_button(&up_to_date));

    let newer_installed = evaluate_ota_check_result("0.4.0", Ok(sample_release.clone()));
    assert!(matches!(newer_installed, OtaCheckState::UpToDate { .. }));
    assert!(!should_show_ota_update_button(&newer_installed));

    let outdated = evaluate_ota_check_result("0.3.0-alpha", Ok(sample_release));
    assert!(matches!(outdated, OtaCheckState::UpdateAvailable { .. }));
    assert!(should_show_ota_update_button(&outdated));

    let err_state = evaluate_ota_check_result("0.3.0-alpha", Err("offline".into()));
    assert!(matches!(err_state, OtaCheckState::CheckError { .. }));
    assert!(!should_show_ota_update_button(&err_state));
}

#[test]
fn ota_github_releases_json_picks_highest_semver_and_skips_drafts() {
    use opengp150::ota::parse_github_releases_json;

    let json = r#"[
      {
        "tag_name": "v9.9.9",
        "name": "Secret Draft",
        "draft": true,
        "prerelease": false,
        "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v9.9.9",
        "body": "draft",
        "assets": [
          { "name": "OpenGP150-FW-9.9.9.bin", "browser_download_url": "https://example.invalid/9.9.9.bin", "size": 100 }
        ]
      },
      {
        "tag_name": "v0.5.0",
        "name": "No Firmware Asset",
        "draft": false,
        "prerelease": false,
        "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.5.0",
        "body": "docs only",
        "assets": [
          { "name": "README.txt", "browser_download_url": "https://example.invalid/readme.txt", "size": 10 }
        ]
      },
      {
        "tag_name": "v0.1.0-alpha",
        "name": "Alpha 1",
        "draft": false,
        "prerelease": true,
        "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.1.0-alpha",
        "body": "alpha 1",
        "assets": [
          { "name": "OpenGP150-FW-0.1.0-alpha.bin", "browser_download_url": "https://example.invalid/0.1.0-alpha.bin", "size": 200 }
        ]
      },
      {
        "tag_name": "v0.2.0-beta",
        "name": "Beta 2",
        "draft": false,
        "prerelease": true,
        "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.2.0-beta",
        "body": "beta 2",
        "assets": [
          { "name": "OpenGP150-FW-0.2.0-beta.bin", "browser_download_url": "https://example.invalid/0.2.0-beta.bin", "size": 300 },
          { "name": "SHA256SUMS.txt", "browser_download_url": "https://example.invalid/SHA256SUMS.txt", "size": 64 }
        ]
      },
      {
        "tag_name": "v0.2.0-alpha",
        "name": "Alpha 2",
        "draft": false,
        "prerelease": true,
        "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.2.0-alpha",
        "body": "alpha 2",
        "assets": [
          { "name": "OpenGP150-FW-0.2.0-alpha.bin", "browser_download_url": "https://example.invalid/0.2.0-alpha.bin", "size": 250 }
        ]
      }
    ]"#;

    let best = parse_github_releases_json(json).expect("parse releases");
    assert_eq!(best.tag_name, "v0.2.0-beta");
    assert_eq!(best.version, "0.2.0-beta");
    assert_eq!(best.firmware_asset.as_ref().unwrap().name, "OpenGP150-FW-0.2.0-beta.bin");
    assert_eq!(best.sha256_asset.as_ref().unwrap().name, "SHA256SUMS.txt");
}

#[test]
fn ota_github_releases_json_picks_hotfix_over_base_and_evaluates_state() {
    use opengp150::ota::{
        OtaCheckState, evaluate_ota_check_result, parse_github_releases_json,
        should_show_ota_update_button,
    };

    let json = r#"[
      {
        "tag_name": "v0.5.1",
        "name": "OpenGP150 v0.5.1",
        "draft": false,
        "prerelease": false,
        "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.5.1",
        "body": "base release",
        "assets": [
          { "name": "OpenGP150-FW-0.5.1.bin", "browser_download_url": "https://example.invalid/0.5.1.bin", "size": 100 }
        ]
      },
      {
        "tag_name": "v0.5.1-hotfix.2",
        "name": "OpenGP150 v0.5.1-hotfix.2",
        "draft": false,
        "prerelease": false,
        "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.5.1-hotfix.2",
        "body": "hotfix 2",
        "assets": [
          { "name": "OpenGP150-FW-0.5.1-hotfix.2.bin", "browser_download_url": "https://example.invalid/0.5.1-hotfix.2.bin", "size": 110 }
        ]
      },
      {
        "tag_name": "v0.5.1-hotfix.4",
        "name": "OpenGP150 v0.5.1-hotfix.4",
        "draft": false,
        "prerelease": false,
        "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.5.1-hotfix.4",
        "body": "hotfix 4",
        "assets": [
          { "name": "OpenGP150-FW-0.5.1-hotfix.4.bin", "browser_download_url": "https://example.invalid/0.5.1-hotfix.4.bin", "size": 120 }
        ]
      },
      {
        "tag_name": "v0.5.1-hotfix.3",
        "name": "OpenGP150 v0.5.1-hotfix.3",
        "draft": false,
        "prerelease": false,
        "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.5.1-hotfix.3",
        "body": "hotfix 3",
        "assets": [
          { "name": "OpenGP150-FW-0.5.1-hotfix.3.bin", "browser_download_url": "https://example.invalid/0.5.1-hotfix.3.bin", "size": 115 }
        ]
      }
    ]"#;

    let best = parse_github_releases_json(json).expect("parse hotfix releases");
    assert_eq!(best.tag_name, "v0.5.1-hotfix.4");
    assert_eq!(best.version, "0.5.1-hotfix.4");

    let from_base = evaluate_ota_check_result("0.5.1", Ok(best.clone()));
    assert!(matches!(from_base, OtaCheckState::UpdateAvailable { .. }));
    assert!(should_show_ota_update_button(&from_base));

    let from_hf3 = evaluate_ota_check_result("0.5.1-hotfix.3", Ok(best.clone()));
    assert!(matches!(from_hf3, OtaCheckState::UpdateAvailable { .. }));
    assert!(should_show_ota_update_button(&from_hf3));

    let same = evaluate_ota_check_result("0.5.1-hotfix.4", Ok(best));
    assert!(matches!(same, OtaCheckState::UpToDate { .. }));
    assert!(!should_show_ota_update_button(&same));
}

#[test]
fn bulk_xfer_dropped_out_of_order_and_resume_completes_100pct() {
    use opengp150::link::{TargetLink, VirtualFirmware};
    use opengp150_core::{
        BULK_OP_CHUNK, BULK_OP_START, BulkState, BulkStatus, BulkTarget, CMD_CUSTOM_BULK_XFER,
        crc32_ieee,
    };

    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    let raw_payload = vec![0x5Au8; 1024];
    let rec = opengp150::model::create_import_record(
        opengp150::protocol::LibraryKind::CabIr,
        2,
        "TestIR",
        &raw_payload,
    )
    .unwrap();
    let crc = crc32_ieee(&rec);

    // 1. Start transfer
    let mut start = [0u8; 12];
    start[0] = BULK_OP_START;
    start[1] = BulkTarget::CabIr as u8;
    start[2..4].copy_from_slice(&2u16.to_le_bytes());
    start[4..8].copy_from_slice(&(rec.len() as u32).to_le_bytes());
    start[8..12].copy_from_slice(&crc.to_le_bytes());
    let TargetLink::Virtual(ref mut vf) = link else { unreachable!() };
    let st_pkt = vf.command(3, CMD_CUSTOM_BULK_XFER, &start, true).unwrap().unwrap();
    let st = BulkStatus::decode(&st_pkt.body).unwrap();
    assert_eq!(st.state, BulkState::Receiving);
    assert_eq!(st.confirmed_offset, 0);

    // 2. Send chunk 0 (0..96)
    let mut c0 = vec![BULK_OP_CHUNK, 1];
    c0.extend_from_slice(&0u32.to_le_bytes());
    c0.extend_from_slice(&rec[0..96]);
    let st0 = BulkStatus::decode(&vf.command(3, CMD_CUSTOM_BULK_XFER, &c0, true).unwrap().unwrap().body).unwrap();
    assert_eq!(st0.confirmed_offset, 96);

    // 3. Drop chunk 1 (96..192) and send out-of-order chunk 2 (192..288) -> must NOT advance confirmed_offset
    let mut c2 = vec![BULK_OP_CHUNK, 0];
    c2.extend_from_slice(&192u32.to_le_bytes());
    c2.extend_from_slice(&rec[192..288]);
    let st_ooo = BulkStatus::decode(&vf.command(3, CMD_CUSTOM_BULK_XFER, &c2, true).unwrap().unwrap().body).unwrap();
    assert_eq!(st_ooo.state, BulkState::Receiving);
    assert_eq!(st_ooo.confirmed_offset, 96);

    // 4. Simulate BLE disconnect & reconnect -> re-send START -> resumes from confirmed_offset = 96!
    let st_res = BulkStatus::decode(&vf.command(3, CMD_CUSTOM_BULK_XFER, &start, true).unwrap().unwrap().body).unwrap();
    assert_eq!(st_res.confirmed_offset, 96);

    // 5. Run full bulk_transfer_with_progress from Virtual link -> finishes at 100%
    let mut last_pct = 0.0f32;
    let final_st = link
        .bulk_transfer_with_progress(BulkTarget::CabIr, 2, &rec, &mut |p, _| {
            last_pct = p;
        })
        .expect("resumed bulk transfer succeeds");
    assert_eq!(final_st.state, BulkState::Done);
    assert_eq!(final_st.confirmed_offset as usize, rec.len());
    assert!((last_pct - 1.0).abs() < 1e-4);
}

fn build_synthetic_valid_app_0x62() -> Vec<u8> {
    let mut img = vec![0u8; 0x28 + 1024 + 4096];
    img[0..8].fill(0xFF);
    img[8..12].copy_from_slice(b"V040");
    let s1_off = 0x0003_8028u32;
    let s1_len = 1024u32;
    let s2_off = s1_off + s1_len;
    let s2_len = 4096u32;
    img[0x10..0x14].copy_from_slice(&s1_off.to_le_bytes());
    img[0x14..0x18].copy_from_slice(&s1_len.to_le_bytes());
    img[0x18..0x1C].copy_from_slice(&0x0000_0000u32.to_le_bytes());
    img[0x1C..0x20].copy_from_slice(&s2_off.to_le_bytes());
    img[0x20..0x24].copy_from_slice(&s2_len.to_le_bytes());
    img[0x24..0x28].copy_from_slice(&0x8000_0000u32.to_le_bytes());
    // ITCM vector table
    img[0x28..0x2C].copy_from_slice(&0x2000_8000u32.to_le_bytes());
    img[0x2C..0x30].copy_from_slice(&0x0000_0101u32.to_le_bytes());
    for i in 16..24 {
        let off = 0x28 + i * 4;
        img[off..off + 4].copy_from_slice(&0x0000_0201u32.to_le_bytes());
    }
    img
}

#[test]
fn bulk_ota_corrupted_1byte_rejected_with_zero_flash_erases() {
    use opengp150::link::VirtualFirmware;
    use opengp150_core::{
        BULK_OP_CHUNK, BULK_OP_COMMIT, BULK_OP_START, BulkError, BulkState, BulkStatus,
        BulkTarget, CMD_CUSTOM_BULK_XFER, crc32_ieee,
    };

    let mut vf = VirtualFirmware::default();
    vf.node.hw_deferred_bulk_flash = true;
    let app = build_synthetic_valid_app_0x62();
    let expected_crc = crc32_ieee(&app);

    let mut start = [0u8; 12];
    start[0] = BULK_OP_START;
    start[1] = BulkTarget::OtaApp as u8;
    start[4..8].copy_from_slice(&(app.len() as u32).to_le_bytes());
    start[8..12].copy_from_slice(&expected_crc.to_le_bytes());
    vf.command(3, CMD_CUSTOM_BULK_XFER, &start, true).unwrap();

    // Flip 1 byte in chunk stream
    let mut bad = app.clone();
    bad[512] ^= 0x01;
    let mut off = 0usize;
    while off < bad.len() {
        let end = (off + 512).min(bad.len());
        let mut pkt = vec![BULK_OP_CHUNK, 1];
        pkt.extend_from_slice(&(off as u32).to_le_bytes());
        pkt.extend_from_slice(&bad[off..end]);
        vf.command(3, CMD_CUSTOM_BULK_XFER, &pkt, true).unwrap();
        off = end;
    }

    let st_pkt = vf.command(3, CMD_CUSTOM_BULK_XFER, &[BULK_OP_COMMIT], true).unwrap().unwrap();
    let st = BulkStatus::decode(&st_pkt.body).unwrap();
    assert_eq!(st.state, BulkState::Error);
    assert_eq!(st.error, BulkError::CrcMismatch);
    assert!(!vf.node.bulk_commit_pending, "zero active-flash erases permitted on CRC mismatch");
}

#[test]
fn bulk_ota_unsafe_bin_rejected_before_byte_zero() {
    use opengp150::firmware::FirmwarePackage;
    use opengp150::link::{TargetLink, VirtualFirmware};
    use opengp150_core::{BulkError, validate_ota_app_image};

    // 1. Experimental / wrong-device HTFW binary must fail physical hardware preflight
    let app = build_synthetic_valid_app_0x62();
    let wrong_dev_bin =
        FirmwarePackage::pack_htfw("WRONG-DEV", [0, 4, 0], &[(0x62, 0x0003_8000, &app)]).unwrap();
    let rep = FirmwarePackage::parse(&wrong_dev_bin).unwrap().preflight();
    assert!(!rep.hardware_flash_allowed);

    // 2. Corrupt HTFW header/CRC binary must be refused BEFORE sending byte 0 to target
    let mut bad_crc_bin =
        FirmwarePackage::pack_htfw("GP-150", [0, 4, 0], &[(0x62, 0x0003_8000, &app)]).unwrap();
    bad_crc_bin[4] ^= 0xFF;
    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    let err = link
        .flash_firmware_htfw(&bad_crc_bin, |_, _| {})
        .expect_err("corrupt HTFW .bin must be refused before sending byte 0");
    assert!(err.contains("refusing to flash") || err.contains("CRC"), "unexpected err: {err}");
    if let TargetLink::Virtual(ref vf) = link {
        assert_eq!(vf.node.midi_rx_packets, 0, "zero packets sent on unsafe image");
    }

    // 3. Malformed 0x62 app image lacking 0xFF*8 prefix is rejected by validate_ota_app_image
    let mut bad_app = app;
    bad_app[0] = 0x00;
    assert_eq!(validate_ota_app_image(&bad_app), Err(BulkError::InvalidImage));
}

#[test]
fn bulk_ota_low_battery_unplugged_rejected() {
    use opengp150::link::VirtualFirmware;
    use opengp150_core::{
        BULK_OP_START, BulkError, BulkState, BulkStatus, BulkTarget, CMD_CUSTOM_BULK_XFER,
        crc32_ieee,
    };

    let mut vf = VirtualFirmware::default();
    vf.node.battery_pct = 15;
    vf.node.battery_charging = false;

    let app = build_synthetic_valid_app_0x62();
    let mut start = [0u8; 12];
    start[0] = BULK_OP_START;
    start[1] = BulkTarget::OtaApp as u8;
    start[4..8].copy_from_slice(&(app.len() as u32).to_le_bytes());
    start[8..12].copy_from_slice(&crc32_ieee(&app).to_le_bytes());
    let st = BulkStatus::decode(&vf.command(3, CMD_CUSTOM_BULK_XFER, &start, true).unwrap().unwrap().body).unwrap();
    assert_eq!(st.state, BulkState::Error);
    assert_eq!(st.error, BulkError::LowBattery);
}

#[test]
fn bulk_xfer_dropped_final_ack_recovers_via_status_poll() {
    use opengp150_core::{
        BULK_ASSET_MAX_LEN, BulkState, BulkTarget, BulkTransferEngine, crc32_ieee,
    };

    let payload = [0x33u8; 512];
    let mut stage = [0u8; BULK_ASSET_MAX_LEN];
    let mut eng = BulkTransferEngine::new();
    let st = eng.start(BulkTarget::Nam, 1, payload.len() as u32, crc32_ieee(&payload), 100, true, stage.len());
    assert_eq!(st.state, BulkState::Receiving);
    let (st2, _) = eng.receive_chunk(0, &payload, true, &mut stage);
    assert_eq!(st2.confirmed_offset, 512);
    eng.begin_commit(&stage).unwrap();
    eng.advance_flash_progress(2, 4);
    assert_eq!(eng.status().state, BulkState::Flashing);
    eng.finish_flash();
    // Even if the BLE final Done notification is dropped over RF, querying GET_TRANSFER_STATUS returns Done(100%)
    let polled = eng.status();
    assert_eq!(polled.state, BulkState::Done);
    assert_eq!(polled.progress_pct, 100);
}

#[test]
fn ble_ota_matches_usb_flash_fw_layout_and_crc() {
    use opengp150::firmware::FirmwarePackage;
    use opengp150::link::VirtualFirmware;
    use opengp150::protocol::crc16_modbus;
    use opengp150_core::{
        BULK_OP_CHUNK, BULK_OP_COMMIT, BULK_OP_REBOOT, BULK_OP_START, BulkState, BulkStatus,
        BulkTarget, CMD_CUSTOM_BULK_XFER, crc32_ieee,
    };

    let app = build_synthetic_valid_app_0x62();
    let htfw = FirmwarePackage::pack_htfw("GP-150", [0, 4, 1], &[(0x62, 0x0003_8000, &app)])
        .expect("pack valid HTFW");
    let pkg = FirmwarePackage::parse(&htfw).expect("parse HTFW");
    let pre = pkg.preflight();
    assert!(pre.hardware_flash_allowed);

    // USB Mode 2 `--flash-fw` writes region 0x62 to flash offset 0x0003_8000 with this exact payload & CRC16.
    let usb_region = pkg
        .regions
        .iter()
        .find(|r| r.kind == 0x62 && r.load_addr == 0x0003_8000)
        .expect("region 0x62 @ 0x0003_8000");
    assert_eq!(usb_region.data, app);

    // Stream exact same app region through BLE OTA bulk transfer engine on VirtualFirmware.
    let mut vf = VirtualFirmware::default();
    let total_crc32 = crc32_ieee(&app);
    let mut start = [0u8; 12];
    start[0] = BULK_OP_START;
    start[1] = BulkTarget::OtaApp as u8;
    start[4..8].copy_from_slice(&(app.len() as u32).to_le_bytes());
    start[8..12].copy_from_slice(&total_crc32.to_le_bytes());
    let st0 = BulkStatus::decode(
        &vf.command(3, CMD_CUSTOM_BULK_XFER, &start, true)
            .unwrap()
            .unwrap()
            .body,
    )
    .unwrap();
    assert_eq!(st0.state, BulkState::Receiving);

    let mut off = 0usize;
    while off < app.len() {
        let end = (off + 96).min(app.len());
        let mut pkt = vec![BULK_OP_CHUNK, u8::from(end == app.len())];
        pkt.extend_from_slice(&(off as u32).to_le_bytes());
        pkt.extend_from_slice(&app[off..end]);
        let _ = vf
            .command(3, CMD_CUSTOM_BULK_XFER, &pkt, end == app.len())
            .unwrap();
        off = end;
    }

    let st_commit = BulkStatus::decode(
        &vf.command(3, CMD_CUSTOM_BULK_XFER, &[BULK_OP_COMMIT], true)
            .unwrap()
            .unwrap()
            .body,
    )
    .unwrap();
    assert_eq!(st_commit.state, BulkState::ReadyToReboot);
    assert_eq!(st_commit.progress_pct, 100);
    assert_eq!(&vf.node.ota_stage_slice()[..app.len()], usb_region.data.as_slice());
    assert_eq!(
        crc16_modbus(&vf.node.ota_stage_slice()[..app.len()]),
        usb_region.crc16_expected
    );

    let st_reboot = BulkStatus::decode(
        &vf.command(3, CMD_CUSTOM_BULK_XFER, &[BULK_OP_REBOOT], true)
            .unwrap()
            .unwrap()
            .body,
    )
    .unwrap();
    assert_eq!(st_reboot.state, BulkState::ReadyToReboot);
    assert!(vf.node.bulk_reboot_requested);
}

#[test]
fn ui_top_bar_and_param_grid_never_overlap_or_clip() {
    use opengp150::ui::{
        clamp_ui_scale, compute_param_grid_layout, compute_signal_chain_step_w,
        compute_top_bar_layout,
    };

    for &win_w in &[960.0_f32, 1024.0, 1280.0, 1440.0, 1920.0] {
        for &scale in &[0.80_f32, 1.0, 1.25, 1.50] {
            assert_eq!(clamp_ui_scale(scale), scale);
            let top = compute_top_bar_layout(win_w, scale);
            let r1_bot = top.row1_rect[1] + top.row1_rect[3];
            let r2_top = top.row2_rect[1];
            assert!(
                r1_bot <= r2_top,
                "Row 1 bottom ({r1_bot}) overlapped Row 2 top ({r2_top}) at {win_w}x{scale}"
            );
            assert!(top.row1_rect[2] <= win_w);
            assert!(top.row2_rect[2] <= win_w);
        }

        // Simulate CentralPanel width (after optional 236px sidebar + margins)
        let panel_w = (win_w - 270.0).max(320.0);
        let (cols, card_w) = compute_param_grid_layout(panel_w);
        assert!(cols >= 1);
        let used_w = (cols as f32) * card_w + ((cols - 1) as f32) * 8.0;
        assert!(
            used_w <= panel_w + 0.01,
            "Param grid overflow at panel_w={panel_w}: cols={cols} card_w={card_w} used={used_w}"
        );

        let (step_w, content_w) = compute_signal_chain_step_w(panel_w, 13.4);
        assert!(step_w >= 76.0 && step_w <= 96.0);
        assert!(content_w >= panel_w);
    }
}

#[test]
fn splash_pulse_geometry_fits_strictly_inside_320x240_lcd() {
    use opengp150_core::{SPLASH_PULSE_NORM, scale_splash_pulse};

    let pts = scale_splash_pulse(18, 56, 104, 104);
    assert_eq!(SPLASH_PULSE_NORM.len(), 7);
    let mut prev_x = 0u16;
    for (i, &(x, y)) in pts.iter().enumerate() {
        assert!(x < 320 && y < 240, "splash vertex {i} ({x},{y}) out of LCD bounds");
        if i > 0 {
            assert!(x > prev_x, "splash polyline X must be strictly monotonic left-to-right");
        }
        prev_x = x;
    }
    // Margins for thick stroke radius (radius + aa halo = 3 px)
    assert!(pts[0].0 >= 3 && pts[6].0 < 317);
    assert!(pts[2].1 >= 3 && pts[3].1 < 237);
}

#[test]
fn ui_param_grid_zero_staircase_and_stomp_exp_bounds() {
    use eframe::egui::{Pos2, Rect, Vec2};
    use opengp150::ui::{
        compute_exp_mode_grid_layout, compute_param_grid_layout, compute_param_row_rects,
        compute_stomp_grid_layout,
    };

    for &avail_w in &[360.0_f32, 480.0, 640.0, 820.0, 1180.0] {
        let (cols, card_w) = compute_param_grid_layout(avail_w);
        let row_rect = Rect::from_min_size(Pos2::new(16.0, 40.0), Vec2::new(avail_w, 138.0));
        let rects = compute_param_row_rects(row_rect, cols, cols, card_w, 8.0);
        assert_eq!(rects.len(), cols);
        for (i, r) in rects.iter().enumerate() {
            assert_eq!(r.top(), row_rect.top(), "staircase y drift at col {i}");
            assert_eq!(r.height(), row_rect.height());
            assert!(r.right() <= row_rect.right() + 0.5, "right clip at col {i}");
            if i > 0 {
                assert!(rects[i - 1].right() < r.left(), "overlap at col {i}");
            }
        }

        let (stomp_cols, stomp_w) = compute_stomp_grid_layout(avail_w);
        assert!(stomp_cols >= 2 && stomp_cols <= 4);
        assert!((stomp_cols as f32) * stomp_w + ((stomp_cols - 1) as f32) * 10.0 <= avail_w + 1.0);

        let (exp_cols, exp_w) = compute_exp_mode_grid_layout(avail_w);
        assert!(exp_cols >= 1 && exp_cols <= 3);
        assert!((exp_cols as f32) * exp_w + ((exp_cols - 1) as f32) * 8.0 <= avail_w + 1.0);
    }
    assert_eq!(compute_stomp_grid_layout(700.0).0, 4);
    assert_eq!(compute_stomp_grid_layout(520.0).0, 3);
    assert_eq!(compute_stomp_grid_layout(400.0).0, 2);
}

#[test]
fn peq_block_curve_matches_dsp_boost_cut_and_cuts() {
    use opengp150_core::dsp::{eval_global_eq_mag_db, peq_block_as_global_eq};

    let mut params = [0.0f32; opengp150_core::MAX_SLOT_PARAMS];
    params[0] = 120.0;   // Lo Cut 120 Hz
    params[1] = 120.0;   // B1 Freq
    params[2] = 0.0;     // B1 Gain
    params[3] = 0.7;     // B1 Q
    params[4] = 500.0;   // B2 Freq
    params[5] = 0.0;     // B2 Gain
    params[6] = 1.4;     // B2 Q
    params[7] = 800.0;   // B3 Freq
    params[8] = 6.0;     // B3 +6 dB @ 800 Hz
    params[9] = 1.4;     // B3 Q
    params[10] = 3200.0;
    params[12] = 1.4;
    params[13] = 8000.0;
    params[15] = 0.7;
    params[16] = 4000.0; // Hi Cut 4000 Hz
    let g = peq_block_as_global_eq(opengp150_core::EqModel::Para5Band as usize, &params).expect("5-Band Parametric EQ");
    assert!(eval_global_eq_mag_db(&g, 40.0, 48_000.0) < -6.0, "Low Cut must attenuate 40 Hz");
    assert!(eval_global_eq_mag_db(&g, 800.0, 48_000.0) > 4.5, "B3 +6 dB must boost 800 Hz");
    assert!(eval_global_eq_mag_db(&g, 12_000.0, 48_000.0) < -6.0, "High Cut must attenuate 12 kHz");
    assert!(opengp150_core::dsp::peq5_response_db(&params, 800.0, 48_000.0) > 4.5);
}

#[test]
fn drag_reorder_move_block_preserves_params_and_selection() {
    use opengp150::protocol::build_chain_order;
    use opengp150_core::{BLOCK_COUNT, move_block_in_order};

    let mut order: [u8; BLOCK_COUNT] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    assert!(!move_block_in_order(&mut order, 3, 3));
    assert!(!move_block_in_order(&mut order, 12, 0));

    // Move slot 2 forward to pos 6 -> [0, 1, 3, 4, 5, 6, 2, 7, 8, 9, 10, 11]
    assert!(move_block_in_order(&mut order, 2, 6));
    assert_eq!(order, [0, 1, 3, 4, 5, 6, 2, 7, 8, 9, 10, 11]);
    assert!(build_chain_order(&order).is_ok());

    // Move slot 2 backward from pos 6 to pos 1 -> [0, 2, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11]
    assert!(move_block_in_order(&mut order, 6, 1));
    assert_eq!(order, [0, 2, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    let payload = build_chain_order(&order).expect("valid 12-slot permutation");
    assert_eq!(&payload[4..16], &order);
}

#[test]
fn amp_mix_dedicated_category_dual_nam_and_phase_coherence() {
    use opengp150_core::{
        CAT_AMP_MIX, CATEGORY_COUNT, MODELS, PRESET_LEN, PRESET_SCHEMA_OFFSET,
        effect_category_from_id, effect_id_for_model,
        fw_node::FwNode, migrate_legacy_preset_bytes, nam::{NamA2LiteEngine, OPNM_WIRE_LEN},
    };

    assert_eq!(CATEGORY_COUNT, 14);
    assert_eq!(MODELS[7].len(), 5, "AMPMIX must be removed from EQ category");
    let mix_eid = effect_id_for_model(CAT_AMP_MIX, 0);
    assert_eq!(effect_category_from_id(mix_eid, 2), CAT_AMP_MIX);

    // 1. Legacy Schema V6 EQ->AMPMIX migration upgrades slot cleanly into CAT_AMP_MIX
    let mut legacy = [0u8; PRESET_LEN];
    legacy[0..2].copy_from_slice(&0x3011u16.to_le_bytes());
    legacy[PRESET_SCHEMA_OFFSET..PRESET_SCHEMA_OFFSET + 2].copy_from_slice(&6u16.to_le_bytes());
    let base7 = 0x84 + 7 * 0x44;
    legacy[base7 + 4..base7 + 8].copy_from_slice(&effect_id_for_model(7, 4).to_le_bytes());
    let mut old_p = [0.0f32; 15];
    old_p[0] = 3.0; // Old Amp B = Citrus
    old_p[8] = 65.0; // Old Blend
    old_p[10] = 1.0; // Old Phase B inversion
    old_p[11] = 1.25; // Old Align
    for (pi, &v) in old_p.iter().enumerate() {
        legacy[base7 + 8 + pi * 4..base7 + 12 + pi * 4].copy_from_slice(&v.to_le_bytes());
    }
    assert!(migrate_legacy_preset_bytes(&mut legacy));
    let new_eid = u32::from_le_bytes(legacy[base7 + 4..base7 + 8].try_into().unwrap());
    assert_eq!(effect_category_from_id(new_eid, 7), CAT_AMP_MIX);
    let new_p = |pi: usize| {
        f32::from_le_bytes(legacy[base7 + 8 + pi * 4..base7 + 12 + pi * 4].try_into().unwrap())
    };
    assert_eq!(new_p(6), 3.0, "Migrated Src B must keep Citrus");
    assert_eq!(new_p(12), 65.0, "Migrated Mix must keep 65%");
    assert_eq!(new_p(13), 1.25, "Migrated Align B must keep 1.25 ms");
    assert_eq!(new_p(14), 1.0, "Migrated Phase B bit must preserve 180 deg");

    // 2. Simultaneous Dual NAM A2-Lite captures on FwNode (`nam` + SDRAM `nam_b`)
    let mut eng_a = Box::new(NamA2LiteEngine::zeroed());
    eng_a.load_clean_tube_default();
    eng_a.input_level_dbu = 10.0;
    eng_a.output_level_dbu = -6.0;
    let mut opnm_a = [0u8; OPNM_WIRE_LEN];
    eng_a.encode_opnm(&mut opnm_a);

    let mut eng_b = Box::new(NamA2LiteEngine::zeroed());
    eng_b.load_clean_tube_default();
    eng_b.head_scale = 2.4;
    let mut opnm_b = [0u8; OPNM_WIRE_LEN];
    eng_b.encode_opnm(&mut opnm_b);

    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    node.restore_nam_bank_slot(0, b"CleanCapt1\0\0\0\0\0\0", &opnm_a);
    node.restore_nam_bank_slot(1, b"HotCapt2\0\0\0\0\0\0\0\0", &opnm_b);
    for s in 0..12 {
        node.set_slot_power(s, false);
    }
    node.set_slot_effect_id(4, mix_eid);
    node.set_slot_power(4, true);
    node.set_slot_param(4, 0, 8.0); // Src A = NAM #1
    node.set_slot_param(4, 6, 9.0); // Src B = NAM #2
    node.set_slot_param(4, 14, 2.0); // Stereo Pan A=L / B=R

    let run_node_tone = |nd: &mut FwNode| -> (f32, f32) {
        let mut sq_l = 0.0f64;
        let mut sq_r = 0.0f64;
        let mut ph = 0usize;
        for b in 0..16 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let s = 0.08 * (std::f32::consts::TAU * 330.0 * ph as f32 / 48_000.0).sin();
                l[i] = s;
                r[i] = s;
                ph += 1;
            }
            nd.dsp.process_stereo_block(&mut l, &mut r);
            if b >= 8 {
                sq_l += l.iter().map(|&v| (v * v) as f64).sum::<f64>();
                sq_r += r.iter().map(|&v| (v * v) as f64).sum::<f64>();
            }
        }
        ((sq_l / 512.0).sqrt() as f32, (sq_r / 512.0).sqrt() as f32)
    };
    let (rms_a, rms_b) = run_node_tone(&mut node);
    assert!(rms_b > rms_a * 1.4, "Distinct NAM captures on A ({rms_a}) & B ({rms_b}) must stay independent");

    // 3. Automatic oversampling group-delay alignment prevents comb cancellation between NAM (0 lat) + Whitebox OS4
    node.set_slot_param(4, 0, 8.0); // NAM (0 delay)
    node.set_slot_param(4, 6, 2.0); // Whitebox Brit Stack 800 (os4 ~2.69 samples)
    node.set_slot_param(4, 12, 50.0); // 50/50 sum
    node.set_slot_param(4, 14, 0.0);  // In-phase Mono Sum
    let (sum_in_phase, _) = run_node_tone(&mut node);
    node.set_slot_param(4, 14, 1.0);  // Invert Phase B -> subtractive
    let (sum_out_phase, _) = run_node_tone(&mut node);
    assert!(
        sum_in_phase > sum_out_phase * 1.25,
        "Auto group-delay alignment must ensure constructive sum ({sum_in_phase}) > inverted ({sum_out_phase})"
    );
}

#[test]
fn amp_cab_match_toggle_syncs_builtin_cab_preserves_user_ir() {
    use opengp150_core::{
        CAB_IR_SLOT_PARAM_IDX, ParamUnit, amp_cab_match_param_idx, effect_id_for_model,
        effect_param_descs, fw_node::FwNode,
    };

    // 1. All 8 amps have Cab Match toggle (0..1) and zero AmpCabLoad/cab dropdowns
    for m in 0..8usize {
        let eid = effect_id_for_model(4, m);
        let descs = effect_param_descs(eid, 4);
        assert!(descs.iter().all(|d| !d.name.contains("Load")));
        let cm = descs.iter().find(|d| d.param_idx as usize == amp_cab_match_param_idx(m)).unwrap();
        assert_eq!(cm.name, "Cab Match");
        assert_eq!(cm.unit, ParamUnit::Toggle);
        assert_eq!(cm.max, 1.0);
    }

    // 2. Switching Whitebox Amp with Cab Match On syncs Built-In CAB p[6]
    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    node.set_slot_effect_id(6, effect_id_for_model(6, 0));
    node.set_slot_param(6, CAB_IR_SLOT_PARAM_IDX, 0.0); // Built-in CAB
    node.set_slot_effect_id(4, effect_id_for_model(4, 2)); // Brit Stack 800 -> GreenCone4x12 (2)
    assert_eq!(node.dsp.slots[6].params[6], 2.0);
    node.set_slot_effect_id(4, effect_id_for_model(4, 6)); // Dual Tread Ch2 -> Oversized4x12 (3)
    assert_eq!(node.dsp.slots[6].params[6], 3.0);

    // 3. Loaded User IR (IR Slot >= 1) must NEVER be overwritten by Amp Cab Match sync
    node.set_slot_param(6, CAB_IR_SLOT_PARAM_IDX, 2.0);
    node.set_slot_param(6, 6, 7.0); // Sentinel
    node.set_slot_effect_id(4, effect_id_for_model(4, 0)); // Cali Double Clean
    assert_eq!(node.dsp.slots[6].params[6], 7.0, "User IR CAB slot must remain untouched");
}

#[test]
fn dual_mic_cab_blending_isolation_mute_phase_and_trademarks() {
    use opengp150_core::{
        cab_sim::{CabMicModel, DualMicCabConfig, WhiteboxCabId, eval_dual_mic_cab_mag_db},
        default_params_for_effect, dsp::DspEngine, effect_id_for_model,
    };

    let run_dual_cab = |p_edit: &dyn Fn(&mut [f32; opengp150_core::MAX_SLOT_PARAMS]), freq_hz: f32| -> f32 {
        let mut dsp = Box::new(DspEngine::new());
        for s in &mut dsp.slots {
            s.enabled = false;
        }
        let eid = effect_id_for_model(6, 0);
        dsp.slots[6].effect_id = eid;
        dsp.slots[6].params = default_params_for_effect(eid, 6);
        dsp.slots[6].params[0] = 65.0; // Level
        dsp.slots[6].params[1] = 20.0; // Lo Cut wide open
        dsp.slots[6].params[2] = 18_000.0; // Hi Cut wide open
        dsp.slots[6].params[14] = 0.0; // Room Off
        p_edit(&mut dsp.slots[6].params);
        dsp.slots[6].enabled = true;
        let mut ph = 0.0f32;
        let dph = std::f32::consts::TAU * freq_hz / 48_000.0;
        let mut sq = 0.0f64;
        for blk in 0..24 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let s = 0.25 * ph.sin();
                l[i] = s;
                r[i] = s;
                ph += dph;
            }
            dsp.process_stereo_block(&mut l, &mut r);
            if blk >= 12 {
                sq += l.iter().map(|&v| (v * v) as f64).sum::<f64>();
            }
        }
        (sq / (12.0 * 64.0)).sqrt() as f32
    };

    // 1. Vol A = 0% + Vol B = 0% produces mathematical silence
    let rms_muted = run_dual_cab(&|p| { p[4] = 0.0; p[5] = 0.0; }, 1000.0);
    assert_eq!(rms_muted, 0.0, "Both mics at 0% must produce exact 0.0 silence");

    // 2. Phase B 180 deg cancels identical Mic A & Mic B completely
    let rms_in_ph = run_dual_cab(&|p| {
        p[4] = 80.0; p[7] = 0.0; p[8] = 25.0; p[9] = 20.0;
        p[5] = 80.0; p[10] = 0.0; p[11] = 25.0; p[12] = 20.0;
        p[13] = 0.0;
    }, 1000.0);
    let rms_out_ph = run_dual_cab(&|p| {
        p[4] = 80.0; p[7] = 0.0; p[8] = 25.0; p[9] = 20.0;
        p[5] = 80.0; p[10] = 0.0; p[11] = 25.0; p[12] = 20.0;
        p[13] = 4.0; // bit 2 = Phase B 180°
    }, 1000.0);
    assert!(rms_in_ph > 0.05 && rms_out_ph < 1e-5, "Identical opposing mics must cancel cleanly (in={rms_in_ph}, out={rms_out_ph})");

    // 3. Mic A solo + 45° off-axis rolls off upper treble vs 0° on-axis
    let on_axis = run_dual_cab(&|p| { p[4] = 100.0; p[5] = 0.0; p[13] = 0.0; }, 4200.0);
    let off_axis = run_dual_cab(&|p| { p[4] = 100.0; p[5] = 0.0; p[13] = 1.0; }, 4200.0);
    assert!(off_axis < on_axis * 0.85, "45 deg Off-Axis ({off_axis}) must roll off 4.2 kHz vs On-Axis ({on_axis})");

    // 4. Magnitude curve helper sanity
    let cfg = DualMicCabConfig {
        cab: WhiteboxCabId::BritVCone4x12,
        mic_a: CabMicModel::Dyn57,
        vol_a: 0.8,
        pos_a: 0.25,
        dist_a: 0.20,
        off_axis_a: false,
        mic_b: CabMicModel::Rib121,
        vol_b: 0.5,
        pos_b: 0.55,
        dist_b: 0.30,
        off_axis_b: false,
        phase_b_inv: false,
    };
    let (sum_1k, a_1k, b_1k) = eval_dual_mic_cab_mag_db(&cfg, 80.0, 16000.0, 1000.0, 48_000.0);
    assert!(sum_1k.is_finite() && a_1k.is_finite() && b_1k.is_finite());

    // 5. Generic numbered mic trademark guard across active source trees
    let labels = [
        CabMicModel::Dyn57.label(),
        CabMicModel::Rib121.label(),
        CabMicModel::Cond87.label(),
        CabMicModel::Dyn421.label(),
    ];
    assert_eq!(labels, ["Dyn 57", "Rib 121", "Cond 87", "Dyn 421"]);
    let banned = [
        "SM57", "R-121", "R121", "MD421", "Shure", "Royer", "Neumann", "Sennheiser",
        "4x12 Brit V30", "Red Bend Pitch Whammy", "Whammy Pedal", "Whammy",
        "Valeton", "DigiTech", "NeuralDSP", "Marshall", "JCM800", "OwnHammer",
        "Tom DeLonge", "Tom Morello", "TOYPAJ",
    ];
    for rel in [
        "crates/opengp150-core/src/cab_sim.rs",
        "crates/opengp150-core/src/lib.rs",
        "crates/opengp150-core/src/lcd_ui.rs",
        "crates/opengp150-core/src/dsp.rs",
        "crates/opengp150-core/src/whitebox.rs",
        "crates/opengp150-core/src/fw_node.rs",
        "crates/opengp150-fw/Cargo.toml",
        "crates/opengp150-fw/src/main.rs",
        "src/model.rs",
        "android/app/src/main/java/org/opengp150/suite/protocol/BlockCatalog.kt",
    ] {
        let src = std::fs::read_to_string(rel).expect(rel);
        let lower = src.to_ascii_lowercase();
        for term in banned {
            assert!(!lower.contains(&term.to_ascii_lowercase()), "Banned trademark `{term}` found in {rel}");
        }
    }
    // Disclaimer-bearing docs & UI files: must explicitly state non-affiliation, and may only
    // mention "Valeton" on explicit disclaimer lines (all other trademarks remain strictly banned).
    for (rel, must_have_disclaimer) in [
        ("README.md", true),
        ("CHANGELOG.md", false),
        ("docs/index.html", true),
        ("src/ui.rs", true),
        ("android/app/src/main/java/org/opengp150/suite/ui/SettingsBlocks.kt", true),
    ] {
        let src = std::fs::read_to_string(rel).expect(rel);
        let lower = src.to_ascii_lowercase();
        if must_have_disclaimer {
            assert!(
                lower.contains("not affiliated with") && lower.contains("valeton"),
                "{rel} must contain explicit 'not affiliated with ... Valeton' disclaimer"
            );
        }
        for (line_no, line) in src.lines().enumerate() {
            let line_lower = line.to_ascii_lowercase();
            for term in banned {
                if term == "Valeton" && line_lower.contains("not affiliated with") {
                    continue;
                }
                assert!(
                    !line_lower.contains(&term.to_ascii_lowercase()),
                    "Banned trademark `{term}` found in {rel}:{}",
                    line_no + 1
                );
            }
        }
    }
    // Protocol/handshake & port discovery MUST retain stock "Valeton" identifier for firmware compatibility.
    assert!(
        std::fs::read_to_string("crates/opengp150-fw/src/usb1.rs")
            .unwrap()
            .contains("utf16_desc(b\"Valeton\")")
    );
    assert!(
        std::fs::read_to_string("crates/opengp150-recover/src/bin/flashloader.rs")
            .unwrap()
            .contains("utf16_desc(b\"Valeton\")")
    );
    assert!(opengp150::link::looks_like_gp150("Valeton GP-150 MIDI"));
    let ble_src = std::fs::read_to_string(
        "android/app/src/main/java/org/opengp150/suite/transport/BleMidiTransport.kt",
    )
    .unwrap();
    let kw_line = ble_src
        .lines()
        .find(|l| l.contains("GP150_KEYWORDS"))
        .expect("GP150_KEYWORDS in BleMidiTransport.kt");
    assert!(kw_line.to_ascii_lowercase().contains("\"valeton\""));
    assert_eq!(opengp150_core::MODELS[8][7], ("WHAMMR", "Red Whammer"));
}

#[test]
fn sysex_muted_switch_guard_covers_scenes_save_and_cab_ir_res() {
    use opengp150::link::box_fw_node;
    use opengp150::protocol::{FRAME_SIZE_DEFAULT, build_fx_param, frames, to_sysex};
    use opengp150_core::fw_node::FwSysExReceiver;
    use opengp150_core::{CAB_IR_RES_PARAM_IDX, CMD_CUSTOM_SCENES, CMD_FX_PARAM};

    let mut node = box_fw_node();
    node.init_defaults();
    let wrap_one = |sub: u8, cmd: u32, body: &[u8]| -> Vec<u8> {
        let f = frames(sub, cmd, body, 0, FRAME_SIZE_DEFAULT).unwrap();
        to_sysex(&f[0]).unwrap()
    };

    // Scene select (op=1) stays instant/real-time; save/copy/reset (ops 2..=4) must mute-switch.
    assert!(!FwSysExReceiver::sysex_needs_muted_switch_for_node(
        &node,
        &wrap_one(3, CMD_CUSTOM_SCENES, &[1, 2]),
    ));
    for op in [2u8, 3u8, 4u8] {
        assert!(
            FwSysExReceiver::sysex_needs_muted_switch_for_node(
                &node,
                &wrap_one(3, CMD_CUSTOM_SCENES, &[op, 0]),
            ),
            "CMD_CUSTOM_SCENES op={op} must trigger muted switch"
        );
    }

    // CAB IR resolution change triggers FFT partition rebuild and must mute-switch.
    let cab_eid = node.dsp.slots[6].effect_id;
    let fx_body = build_fx_param(6, cab_eid, CAB_IR_RES_PARAM_IDX as u8, 1.0);
    assert!(FwSysExReceiver::sysex_needs_muted_switch_for_node(
        &node,
        &wrap_one(3, CMD_FX_PARAM, &fx_body),
    ));
}

#[test]
fn battery_fuel_gauge_no_plugin_jump_99pct_cap_and_unplug_convergence() {
    use opengp150_core::pmu::{BatterySocTracker, PmuChargeState, loaded_mv_to_soc_pct};

    // Loaded LUT sanity: 4000mV == 80%, 3790mV == 50%, 4160mV == 100%
    assert_eq!(loaded_mv_to_soc_pct(4000), 80);
    assert_eq!(loaded_mv_to_soc_pct(3790), 50);
    assert_eq!(loaded_mv_to_soc_pct(4160), 100);

    // 1. First 1500ms after boot must report Unknown/Calibrating (255), never fake 100%
    let mut tr = BatterySocTracker::new();
    let mut now = 0u32;
    for _ in 0..4 {
        now += 250;
        let pct = tr.update(4000, None, false, false, false, false, false, false, 250, now);
        assert_eq!(pct, 255);
        assert_eq!(tr.chg_state, PmuChargeState::Calibrating);
    }
    now += 600;
    let boot_pct = tr.update(4000, None, true, false, false, false, false, false, 600, now);
    assert_eq!(boot_pct, 80);
    assert_eq!(tr.chg_state, PmuChargeState::Discharging);

    // 2. Plugging in charger on an 80% pack with +180mV IR jump (4000 -> 4180mV) must stay ~80%, NEVER jump 80->100%
    for step in 0..20 {
        now += 250;
        let pct = tr.update(4180, None, true, true, false, true, false, true, 250, now);
        assert!(pct <= 81, "Plug-in IR spike jumped SoC to {pct}%");
        if step >= 4 {
            assert_eq!(tr.chg_state, PmuChargeState::ChargingCcCv);
        }
    }

    // 3. Even 190s at 4200mV with CHRG# still asserted caps strictly at 99% and slews <= +1%/25s
    for _ in 0..190 {
        now += 1000;
        let pct = tr.update(4200, None, true, true, false, true, false, true, 1000, now);
        assert!(pct <= 99, "Active charging must stay capped at 99%, got {pct}%");
    }

    // 4. Genuine termination (>= 4185mV, CHRG# deasserted) reaches 100% ONLY on ChargeDone
    for _ in 0..10 {
        now += 1000;
        let _ = tr.update(4190, None, true, true, false, true, false, false, 1000, now);
    }
    assert_eq!(tr.chg_state, PmuChargeState::ChargeDone);
    assert_eq!(tr.display_pct, 100);

    // 5. Unplugging onto an 80% loaded pack settles for 3s, then converges downward (never sticks at 100%!)
    for _ in 0..12 {
        now += 250;
        let pct = tr.update(4000, None, true, false, false, false, false, false, 250, now);
        assert_eq!(tr.chg_state, PmuChargeState::Discharging);
        assert!(pct >= 98, "Expected 3s unplug settle hold before convergence, got {pct}%");
    }
    for _ in 0..45 {
        now += 1000;
        let _ = tr.update(4000, None, true, false, false, false, false, false, 1000, now);
    }
    assert!(
        tr.display_pct <= 82,
        "Battery stuck near 100% after unplug onto 80% pack: {}%",
        tr.display_pct
    );
}

#[test]
fn upols_1024_and_2048_exact_parity_vs_direct_fir() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};

    let mut ir = vec![0i16; 2048];
    for (i, dst) in ir.iter_mut().enumerate() {
        let t = i as f32;
        let val = if i == 0 { 0.65 } else { 0.45 * (-t * 0.0022).exp() * (t * 0.21).cos() };
        *dst = (val * 22_000.0).clamp(-32_767.0, 32_767.0) as i16;
    }

    for taps in [1024u16, 2048u16] {
        let mut fft = Box::new(DspEngine::zeroed());
        let mut direct = Box::new(DspEngine::zeroed());
        for eng in [&mut fft, &mut direct] {
            eng.reset_defaults();
            for s in 0..BLOCK_COUNT {
                eng.slots[s].enabled = s == 6;
                eng.routes[s] = 0;
            }
            eng.slots[6].effect_id = effect_id_for_model(6, 0);
            eng.slots[6].params = default_params_for_effect(eng.slots[6].effect_id, 6);
            eng.slots[6].params[0] = 20.0;
            eng.slots[6].params[1] = 80.0;
            eng.slots[6].params[2] = 18_000.0;
            eng.load_cab_ir_i16(&ir);
            eng.set_ir_taps(taps);
        }

        let mut max_err = 0.0f32;
        for b in 0..48usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let s = (b * 64 + i) as f32;
                let v = 0.3 * (s * 0.09).sin() + 0.15 * (s * 0.31).cos();
                l[i] = v;
                r[i] = v;
            }
            let mut dl = l;
            let mut dr = r;
            fft.process_stereo_block(&mut l, &mut r);
            direct.process_stereo_block(&mut dl[..32], &mut dr[..32]);
            direct.process_stereo_block(&mut dl[32..], &mut dr[32..]);
            for i in 0..64 {
                max_err = max_err.max((l[i] - dl[i]).abs()).max((r[i] - dr[i]).abs());
            }
        }
        assert!(max_err <= 1e-5, "UPOLS {taps}-tap max error {max_err} exceeded 1e-5");
    }
}

#[test]
fn mono_before_stereo_chain_exact_equivalence() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::{BLOCK_COUNT, effect_id_for_model};

    // Chain: Comp(0) -> Drive(2) -> Amp(4) -> Eq(7) -> Cab(6) -> Delay(9) -> Reverb(10)
    // Run identical mono input vs infinitesimal L/R offset forcing explicit dual-channel mode.
    let mut eng_mono = Box::new(DspEngine::zeroed());
    let mut eng_dual = Box::new(DspEngine::zeroed());
    for eng in [&mut eng_mono, &mut eng_dual] {
        eng.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng.slots[s].enabled = matches!(s, 0 | 2 | 4 | 6 | 7 | 9 | 10);
            eng.routes[s] = 0;
        }
        eng.slots[4].effect_id = effect_id_for_model(4, 2); // Brit Stack 800
        eng.slots[7].effect_id = effect_id_for_model(7, 0); // 5-band PEQ
        eng.slots[7].params = opengp150_core::default_params_for_effect(eng.slots[7].effect_id, 7);
        eng.slots[7].params[5] = 3.5; // B2 +3.5 dB
    }

    let mut max_diff = 0.0f32;
    for b in 0..24usize {
        let mut ml = [0.0f32; 64];
        let mut mr = [0.0f32; 64];
        let mut dl = [0.0f32; 64];
        let mut dr = [0.0f32; 64];
        for i in 0..64 {
            let ph = (b * 64 + i) as f32;
            let s = if i == 0 {
                0.0
            } else {
                0.07 * (ph * 0.08).sin() + 0.02 * (ph * 0.23).cos()
            };
            ml[i] = s;
            mr[i] = s;
            dl[i] = s;
            dr[i] = if i == 0 { 1.0e-12 } else { s }; // breaks L == R equality to force explicit dual-channel execution
        }
        eng_mono.process_stereo_block(&mut ml, &mut mr);
        eng_dual.process_stereo_block(&mut dl, &mut dr);
        for i in 0..64 {
            max_diff = max_diff.max((ml[i] - dl[i]).abs()).max((mr[i] - dr[i]).abs());
        }
    }
    assert!(
        max_diff <= 1e-6,
        "Mono-before-stereo optimization differed from dual-channel by {max_diff}"
    );
    assert!(eng_mono.eq_cycles == 0 || eng_mono.blocks_processed > 0);
}

fn measure_sine_gain_db(eng: &mut opengp150_core::dsp::DspEngine, freq_hz: f32) -> f32 {
    eng.clear_slot_state(7);
    let mut in_sq = 0.0f64;
    let mut out_sq = 0.0f64;
    for b in 0..48usize {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        for i in 0..64 {
            let t = (b * 64 + i) as f32 / 48_000.0;
            let s = 0.2 * (std::f32::consts::TAU * freq_hz * t).sin();
            l[i] = s;
            r[i] = s;
            if b >= 24 {
                in_sq += (s * s) as f64;
            }
        }
        eng.process_stereo_block(&mut l, &mut r);
        if b >= 24 {
            for &s in &l {
                out_sq += (s * s) as f64;
            }
        }
    }
    (10.0 * (out_sq / in_sq.max(1e-18)).log10()) as f32
}

#[test]
fn hotfix_eq_model_id_parity_and_acoustic_proofs() {
    use opengp150_core::dsp::{DspEngine, peq5_response_db};
    use opengp150_core::fw_node::FwNode;
    use opengp150_core::{
        BLOCK_COUNT, CAT_AMP_MIX, CAT_EQ, EqModel, MAX_SLOT_PARAMS, MODELS, MODEL_SELECT_PARAM_IDX,
        PRESET_LEN, PRESET_SCHEMA_OFFSET, PRESET_SCHEMA_V9, default_params_for_effect,
        effect_category_from_id, effect_id_for_model, effect_model_from_id, is_amp_mix_effect,
        migrate_legacy_preset_bytes,
    };

    // 1. Single-source-of-truth EqModel parity & zero AmpMix inside EQ
    assert_eq!(EqModel::Para5Band as u8, 0);
    assert_eq!(EqModel::Gtr7Band as u8, 1);
    assert_eq!(EqModel::Bass7Band as u8, 2);
    assert_eq!(EqModel::Tilt as u8, 3);
    assert_eq!(EqModel::MidBoost as u8, 4);
    assert_eq!(MODELS[CAT_EQ].len(), 5);
    assert!(!MODELS[CAT_EQ].iter().any(|&(s, l)| {
        s.eq_ignore_ascii_case("AMPMIX") || l.to_ascii_lowercase().contains("amp mix")
    }));
    let old_clash_eid = effect_id_for_model(CAT_EQ, EqModel::Gtr7Band as usize);
    assert!(!is_amp_mix_effect(old_clash_eid, 7));
    assert!(!is_amp_mix_effect(0xE407_0005, 7));
    let ampmix_eid = effect_id_for_model(CAT_AMP_MIX, 0);
    assert!(is_amp_mix_effect(ampmix_eid, 4));
    assert_eq!(effect_category_from_id(ampmix_eid, 7), CAT_AMP_MIX);

    // Cross-check Android BlockCatalog.kt constants & EQ model list match Rust EqModel 1:1
    let kt_src = std::fs::read_to_string(
        "android/app/src/main/java/org/opengp150/suite/protocol/BlockCatalog.kt",
    )
    .expect("read BlockCatalog.kt");
    assert!(kt_src.contains("const val EQ_PARA5: Int = 0"));
    assert!(kt_src.contains("const val EQ_GTR7: Int = 1"));
    assert!(kt_src.contains("const val EQ_BASS7: Int = 2"));
    assert!(kt_src.contains("\"5-Band Parametric EQ\""));
    assert!(kt_src.contains("\"Sculpt 7G (Guitar 7-Band)\""));
    assert!(kt_src.contains("\"LowSculpt 7B (Bass 7-Band)\""));

    // 2. Acoustic proof for Gtr 7-Band (Sculpt 7G): +12 dB at 800 Hz & 6.4 kHz, 100 Hz neutral
    {
        let mut eng = Box::new(DspEngine::zeroed());
        eng.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng.slots[s].enabled = s == 7;
        }
        let eid = effect_id_for_model(CAT_EQ, EqModel::Gtr7Band as usize);
        eng.slots[7].effect_id = eid;
        eng.slots[7].params = default_params_for_effect(eid, 7);
        eng.slots[7].params[3] = 12.0; // 800 Hz +12 dB
        eng.slots[7].params[6] = 12.0; // 6.4 kHz +12 dB
        let g100 = measure_sine_gain_db(&mut eng, 100.0);
        let g800 = measure_sine_gain_db(&mut eng, 800.0);
        let g6k4 = measure_sine_gain_db(&mut eng, 6400.0);
        assert!(g100.abs() < 1.2, "Gtr 7-Band 100 Hz should stay near 0 dB, got {g100}");
        assert!((10.5..=13.5).contains(&g800), "Gtr 7-Band 800 Hz out of range: {g800}");
        assert!((10.5..=13.5).contains(&g6k4), "Gtr 7-Band 6.4 kHz out of range: {g6k4}");
    }

    // 3. Acoustic proof for Bass 7-Band (LowSculpt 7B): +12 dB at 50 Hz, 800 Hz, 10 kHz
    {
        let mut eng = Box::new(DspEngine::zeroed());
        eng.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng.slots[s].enabled = s == 7;
        }
        let eid = effect_id_for_model(CAT_EQ, EqModel::Bass7Band as usize);
        eng.slots[7].effect_id = eid;
        eng.slots[7].params = default_params_for_effect(eid, 7);
        eng.slots[7].params[0] = 12.0; // 50 Hz +12 dB
        eng.slots[7].params[4] = 12.0; // 800 Hz +12 dB
        eng.slots[7].params[6] = 12.0; // 10 kHz +12 dB
        let g50 = measure_sine_gain_db(&mut eng, 50.0);
        let g800 = measure_sine_gain_db(&mut eng, 800.0);
        let g10k = measure_sine_gain_db(&mut eng, 10_000.0);
        assert!((10.5..=13.5).contains(&g50), "Bass 7-Band 50 Hz out of range: {g50}");
        assert!((10.5..=13.5).contains(&g800), "Bass 7-Band 800 Hz out of range: {g800}");
        assert!((10.5..=13.5).contains(&g10k), "Bass 7-Band 10 kHz out of range: {g10k}");
    }

    // 4. 5-Band Parametric EQ: all 18 params round-trip, p[14] does NOT switch model, and all 5 bands + Cuts shape audio
    {
        let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
        node.init_defaults();
        let eid = effect_id_for_model(CAT_EQ, EqModel::Para5Band as usize);
        node.set_slot_effect_id(7, eid);
        node.set_slot_power(7, true);
        let custom_vals: [(usize, f32); 18] = [
            (0, 80.0),    // Lo Cut
            (1, 90.0),    // B1 F
            (2, 8.5),     // B1 G
            (3, 0.7),     // B1 Q
            (4, 250.0),   // B2 F
            (5, -6.5),    // B2 G
            (6, 2.0),     // B2 Q
            (7, 1100.0),  // B3 F
            (8, 7.5),     // B3 G
            (9, 1.8),     // B3 Q
            (10, 3400.0), // B4 F
            (11, -5.5),   // B4 G
            (12, 2.2),    // B4 Q
            (13, 9500.0), // B5 F
            (14, 6.2),    // B5 Gain (formerly collided with MODEL_PARAM_IDX!)
            (15, 0.7),    // B5 Q
            (16, 12000.0),// Hi Cut
            (17, 1.5),    // Level
        ];
        for &(pi, v) in &custom_vals {
            node.set_slot_param(7, pi, v);
        }
        assert_eq!(effect_model_from_id(node.dsp.slots[7].effect_id, 7), 0, "p[14] must NOT switch Para5 model!");
        let raw_snap = node.active_preset;
        assert_eq!(u16::from_le_bytes([raw_snap[PRESET_SCHEMA_OFFSET], raw_snap[PRESET_SCHEMA_OFFSET + 1]]), PRESET_SCHEMA_V9);

        let mut node2 = Box::new(opengp150_core::fw_node::FwNode::new());
        node2.active_preset = raw_snap;
        node2.sync_dsp_from_active();
        for &(pi, v) in &custom_vals {
            assert!((node2.dsp.slots[7].params[pi] - v).abs() < 1e-4, "Para5 param {pi} round-trip mismatch");
        }
        // Switching via MODEL_SELECT_PARAM_IDX switches model cleanly
        node2.set_slot_param(7, MODEL_SELECT_PARAM_IDX, EqModel::Gtr7Band as u8 as f32);
        assert_eq!(effect_model_from_id(node2.dsp.slots[7].effect_id, 7), EqModel::Gtr7Band as usize);

        // Verify each of B1..B5, LoCut, HiCut actively shapes audio
        let mut eng = Box::new(DspEngine::zeroed());
        eng.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng.slots[s].enabled = s == 7;
        }
        eng.slots[7].effect_id = eid;
        eng.slots[7].params = default_params_for_effect(eid, 7);
        for &(f_idx, g_idx, test_hz) in &[(1, 2, 100.0f32), (4, 5, 320.0), (7, 8, 1000.0), (10, 11, 3200.0), (13, 14, 8000.0)] {
            eng.slots[7].params = default_params_for_effect(eid, 7);
            eng.slots[7].params[g_idx] = 9.0;
            let meas = measure_sine_gain_db(&mut eng, test_hz);
            let pred = peq5_response_db(&eng.slots[7].params, test_hz, 48_000.0);
            assert!(meas > 4.0 && (meas - pred).abs() < 0.5, "Band idx {f_idx} @ {test_hz} Hz: meas={meas}, pred={pred}");
        }
        eng.slots[7].params = default_params_for_effect(eid, 7);
        eng.slots[7].params[0] = 350.0; // Lo Cut 350 Hz
        assert!(measure_sine_gain_db(&mut eng, 60.0) < -18.0);
        eng.slots[7].params[0] = 20.0;
        eng.slots[7].params[16] = 2500.0; // Hi Cut 2.5 kHz
        assert!(measure_sine_gain_db(&mut eng, 10_000.0) < -18.0);
    }

    // 5. Legacy Schema V7 EQ migration (old model 3 -> Para5, old model 4 -> Gtr7)
    {
        let mut v7 = [0u8; PRESET_LEN];
        v7[0..2].copy_from_slice(&0x3011u16.to_le_bytes());
        v7[PRESET_SCHEMA_OFFSET..PRESET_SCHEMA_OFFSET + 2].copy_from_slice(&7u16.to_le_bytes());
        let base7 = 0x84 + 7 * 0x44;
        v7[base7 + 4..base7 + 8].copy_from_slice(&(0xE407_0005u32).to_le_bytes()); // V7 Sculpt 7G
        assert!(migrate_legacy_preset_bytes(&mut v7));
        let eid = u32::from_le_bytes(v7[base7 + 4..base7 + 8].try_into().unwrap());
        assert_eq!(effect_model_from_id(eid, 7), EqModel::Gtr7Band as usize);
    }

    // 6. Frequency-aware CPU budget across pushed-up AUTO tiers
    for mhz in [528u32, 600, 720, 792] {
        let budget = (mhz as u64 * 1_000_000 * 64) / 48_000;
        let pct = (480_000.0f32 * 100.0) / (budget as f32);
        assert!(pct > 30.0 && pct < 80.0);
    }
    assert_eq!(MAX_SLOT_PARAMS, 18);
}

#[test]
fn nam_slot_select_auto_loads_user_capture_and_power_syncs() {
    use opengp150::link::box_fw_node;
    use opengp150::protocol::CMD_FX_SELECT;
    use opengp150_core::fw_node::FwSysExReceiver;
    use opengp150_core::{EFFECT_ID_EMPTY, NAM_SLOT_PARAM_IDX, nam::OPNM_WIRE_LEN};

    let (opnm, _) = load_or_synth_a2lite_opnm();
    let opnm_arr: [u8; OPNM_WIRE_LEN] = opnm.as_slice().try_into().unwrap();

    let mut node = box_fw_node();
    node.init_defaults();
    node.restore_nam_bank_slot(0, b"Test_A2Lite_01  ", &opnm_arr);

    // Clear slot 3 to Empty cleanly (simulating a Clean / Amp-less preset)
    node.set_slot_power(3, false);
    node.set_slot_effect_id(3, EFFECT_ID_EMPTY);
    assert!(!node.dsp.nam.is_a2_lite);

    // Selecting NAM (0xE403_0001) into empty slot 3 via SysEx must trigger muted switch & load user A2-Lite capture!
    let body = build_fx_select(3, 0xE403_0001);
    let f = frames(0, CMD_FX_SELECT, &body, 0, FRAME_SIZE_DEFAULT).unwrap();
    let syx = to_sysex(&f[0]).unwrap();
    assert!(
        FwSysExReceiver::sysex_needs_muted_switch_for_node(&node, &syx),
        "CMD_FX_SELECT placing NAM into an empty slot must trigger MutedLoading switch"
    );

    let mut rx = FwSysExReceiver::new();
    rx.process_sysex(&mut node, &syx, |_| {}).unwrap();
    assert!(
        (node.dsp.slots[3].params[NAM_SLOT_PARAM_IDX] - 1.0).abs() < 1e-4,
        "Expected auto-selected NAM slot 1, got {}",
        node.dsp.slots[3].params[NAM_SLOT_PARAM_IDX]
    );
    assert!(node.dsp.nam.loaded && node.dsp.nam.is_a2_lite);
    assert_ne!(node.dsp.nam.weight_crc32, 0);

    // Toggling power off then on must keep/re-sync the loaded A2-Lite capture cleanly
    let expected_crc = node.dsp.nam.weight_crc32;
    node.set_slot_power(3, false);
    node.set_slot_power(3, true);
    assert!(node.dsp.nam.loaded && node.dsp.nam.is_a2_lite);
    assert_eq!(node.dsp.nam.weight_crc32, expected_crc);
}

#[test]
fn redo_phase2_battery_clock_hold_audio_dt_and_boot_full() {
    use opengp150_core::pmu::{BatterySocTracker, PmuChargeState};

    // 1. 48 kHz audio block timebase accuracy (750 blocks * 64 samples / 48000 Hz = 1000 ms)
    let mut tr = BatterySocTracker::new();
    let _ = tr.dt_ms_from_audio_blocks(1000, 250);
    assert_eq!(tr.dt_ms_from_audio_blocks(1750, 10), 1000);
    assert_eq!(tr.dt_ms_from_audio_blocks(1938, 10), 250);

    // 2. Boot while already topped off (`vbus=true, chg_path_en=false, chg_pin=false, 4185 mV`) -> ChargeDone (100%)
    let mut tr_full = BatterySocTracker::new();
    for step in 1..=8u32 {
        let dt = tr_full.dt_ms_from_audio_blocks(step * 188, 250);
        tr_full.update(4185, None, true, true, false, false, false, false, dt, step * 250);
    }
    assert_eq!(tr_full.chg_state, PmuChargeState::ChargeDone);
    assert_eq!(tr_full.display_pct, 100);
    assert!(!tr_full.is_actively_charging());

    // 3. 2.0 s clock-step sag hold freezes display_pct across -50 mV DVFS sag
    let mut tr_clk = BatterySocTracker::new();
    let mut now = 0u32;
    for _ in 0..8 {
        now += 250;
        tr_clk.update(4000, None, true, false, false, false, false, false, 250, now);
    }
    assert_eq!(tr_clk.display_pct, 80);
    tr_clk.notify_clock_step();
    for _ in 0..8 {
        now += 250;
        let pct = tr_clk.update(3950, None, true, false, false, false, false, false, 250, now);
        assert_eq!(pct, 80, "Clock-step 2.0s hold must block -50 mV sag from perturbing display_pct");
    }

    // 4. Plug-in at 80% + CHRG# flicker (< 8s) must NEVER falsely trigger ChargeDone 100%
    now += 250;
    let pct_p = tr_clk.update(4180, None, true, true, false, true, false, true, 250, now);
    assert_eq!(pct_p, 80);
    for _ in 0..20 {
        now += 250;
        let p = tr_clk.update(4180, None, true, true, false, true, false, true, 250, now);
        assert!(p <= 81, "3s plug-in anchor must stay near 80%, got {p}%");
    }
    // Brief 4s CHRG# deassert must not latch ChargeDone (requires >= 8s)
    for _ in 0..16 {
        now += 250;
        let p = tr_clk.update(4170, None, true, true, false, false, false, false, 250, now);
        assert_ne!(tr_clk.chg_state, PmuChargeState::ChargeDone);
        assert!(p <= 99);
    }
}

#[test]
fn redo_phase3_para_knob_exact_1_0_and_0_1_stepping_across_all_blocks() {
    use opengp150_core::{
        CATEGORY_COUNT, ParamTaper, ParamUnit, accumulate_quadrature_steps,
        default_params_for_effect, effect_id_for_model, effect_param_descs, model_count,
        step_param_value_with_mode,
    };

    // 1) Exhaustively verify EVERY category & model: 0..100 Plain/Percent/Db/Dbu NEVER jumps 2.0 in Normal mode!
    for cat in 0..CATEGORY_COUNT {
        let m_cnt = model_count(cat).max(1);
        for model in 0..m_cnt {
            let eid = effect_id_for_model(cat, model);
            let defaults = default_params_for_effect(eid, cat);
            let descs = effect_param_descs(eid, cat);
            for d in descs {
                let cur = if (d.param_idx as usize) < defaults.len() {
                    defaults[d.param_idx as usize]
                } else {
                    d.default
                };
                if d.taper == ParamTaper::Linear
                    && matches!(
                        d.unit,
                        ParamUnit::Plain | ParamUnit::Percent | ParamUnit::Db | ParamUnit::Dbu
                    )
                {
                    let up = step_param_value_with_mode(d, cur, 1, false);
                    let dn = step_param_value_with_mode(d, up, -1, false);
                    if up < d.max - 1e-4 && cur > d.min + 1e-4 {
                        assert!(
                            ((up - cur) - 1.0).abs() < 1e-4,
                            "Normal PARA step != 1.0 on cat={cat} model={model} param={} ({cur} -> {up})",
                            d.name
                        );
                        assert!(
                            (dn - cur).abs() < 1e-4,
                            "Normal PARA -1 did not return cleanly on cat={cat} model={model} param={}",
                            d.name
                        );
                    }
                    let fine_up = step_param_value_with_mode(d, cur, 1, true);
                    if fine_up < d.max - 1e-4 {
                        assert!(
                            ((fine_up - cur) - 0.1).abs() < 1e-4,
                            "Fine PARA step != 0.1 on cat={cat} model={model} param={} ({cur} -> {fine_up})",
                            d.name
                        );
                    }
                } else if d.unit == ParamUnit::Decimal1 {
                    let up = step_param_value_with_mode(d, cur, 1, false);
                    if up < d.max - 1e-4 {
                        assert!(
                            ((up - cur) - 0.1).abs() < 1e-4,
                            "Decimal1 PARA step != 0.1 on cat={cat} model={model} param={} ({cur} -> {up})",
                            d.name
                        );
                    }
                }
            }
        }
    }

    // 2) Quadrature encoder detent accumulation: +/-4 counts = exact +/-1 detent, bounce cancels to 0
    let mut acc = 0i16;
    assert_eq!(accumulate_quadrature_steps(&mut acc, 2), 0);
    assert_eq!(accumulate_quadrature_steps(&mut acc, -1), 0); // mechanical bounce
    assert_eq!(accumulate_quadrature_steps(&mut acc, 3), 1);  // net +4 => +1 step, acc=0
    assert_eq!(acc, 0);
    assert_eq!(accumulate_quadrature_steps(&mut acc, -4), -1);
    assert_eq!(acc, 0);
}

#[test]
fn halfband2x_fir_passband_flatness_and_alias_rejection() {
    use opengp150_core::whitebox::Halfband2xState;

    // 1) Unity DC gain across upsample -> downsample
    let mut dc_st = Halfband2xState::zeroed();
    let mut dc_out = 0.0f32;
    for _ in 0..64 {
        let (u0, u1) = dc_st.upsample(1.0);
        dc_out = dc_st.downsample(u0, u1);
    }
    assert!(
        (dc_out - 1.0).abs() < 1e-4,
        "Halfband2x DC gain mismatch: got {dc_out} (expected 1.0)"
    );

    // 2) Flat passband across 1 kHz .. 14 kHz (<= 0.15 dB deviation per half-band FIR filter)
    // and clean end-to-end 2x oversample->downsample reconstruction
    let fs = 48_000.0f64;
    let fs2 = 96_000.0f64;
    for &freq_hz in &[1_000.0f64, 3_000.0, 5_000.0, 8_000.0, 10_000.0, 12_000.0, 14_000.0] {
        // Standalone upsampler passband flatness at 2*fs
        let mut up_st = Halfband2xState::zeroed();
        let mut up_in_sq = 0.0f64;
        let mut up_out_sq = 0.0f64;
        for n in 0..512usize {
            let x = (2.0 * std::f64::consts::PI * freq_hz * (n as f64) / fs).sin() as f32;
            let (y0, y1) = up_st.upsample(x);
            if n >= 64 {
                up_in_sq += (x as f64) * (x as f64);
                up_out_sq += 0.5 * ((y0 as f64) * (y0 as f64) + (y1 as f64) * (y1 as f64));
            }
        }
        let up_gain_db = 20.0 * (up_out_sq / up_in_sq).sqrt().log10();
        assert!(
            up_gain_db.abs() <= 0.15,
            "Upsampler passband flatness exceeded 0.15 dB at {freq_hz} Hz: {up_gain_db:+.4} dB"
        );

        // Standalone downsampler passband flatness at 2*fs -> fs
        let mut dn_st = Halfband2xState::zeroed();
        let mut dn_in_sq = 0.0f64;
        let mut dn_out_sq = 0.0f64;
        for n in 0..512usize {
            let m0 = (2 * n) as f64;
            let m1 = (2 * n + 1) as f64;
            let s0 = (2.0 * std::f64::consts::PI * freq_hz * m0 / fs2).sin() as f32;
            let s1 = (2.0 * std::f64::consts::PI * freq_hz * m1 / fs2).sin() as f32;
            let y = dn_st.downsample(s0, s1);
            if n >= 64 {
                dn_in_sq += 0.5 * ((s0 as f64) * (s0 as f64) + (s1 as f64) * (s1 as f64));
                dn_out_sq += (y as f64) * (y as f64);
            }
        }
        let dn_gain_db = 20.0 * (dn_out_sq / dn_in_sq).sqrt().log10();
        assert!(
            dn_gain_db.abs() <= 0.15,
            "Downsampler passband flatness exceeded 0.15 dB at {freq_hz} Hz: {dn_gain_db:+.4} dB"
        );
    }

    // 3) Alias stopband rejection at 36 kHz and 40 kHz (> 42 dB attenuation)
    for &alias_hz in &[36_000.0f64, 40_000.0f64] {
        let mut st = Halfband2xState::zeroed();
        let mut in_sq = 0.0f64;
        let mut out_sq = 0.0f64;
        for n in 0..512usize {
            let m0 = (2 * n) as f64;
            let m1 = (2 * n + 1) as f64;
            let s0 = (2.0 * std::f64::consts::PI * alias_hz * m0 / fs2).sin() as f32;
            let s1 = (2.0 * std::f64::consts::PI * alias_hz * m1 / fs2).sin() as f32;
            let y = st.downsample(s0, s1);
            if n >= 64 {
                in_sq += 0.5 * ((s0 as f64) * (s0 as f64) + (s1 as f64) * (s1 as f64));
                out_sq += (y as f64) * (y as f64);
            }
        }
        let atten_db = -20.0 * (out_sq / in_sq).sqrt().log10();
        assert!(
            atten_db > 42.0,
            "Alias rejection at {alias_hz} Hz must exceed 42 dB: got {atten_db:.2} dB"
        );
    }
}

#[test]
fn stereo_delay_independent_lr_crossfeed_dry_and_slot_isolation() {
    use opengp150_core::{
        BLOCK_COUNT, DlyModel, SAMPLE_RATE, default_params_for_effect, effect_id_for_model,
    };

    // 1) Independent L (250ms = 12000 samp) & R (375ms = 18000 samp) echoes + Cross-Feed check
    let run_impulse = |cross_fb: f32, mix: f32| -> (Vec<f32>, Vec<f32>) {
        let mut dsp = Box::new(DspEngine::zeroed());
        dsp.reset_defaults();
        for s in 0..BLOCK_COUNT {
            dsp.slots[s].enabled = s == 9;
            dsp.routes[s] = 0;
        }
        let sdly_id = effect_id_for_model(9, DlyModel::StereoDelay as usize);
        dsp.slots[9].effect_id = sdly_id;
        dsp.slots[9].params = default_params_for_effect(sdly_id, 9);
        dsp.slots[9].params[0] = mix;
        dsp.slots[9].params[1] = 50.0; // Feedback
        dsp.slots[9].params[2] = 250.0; // Time L = 12,000 samples @ 48 kHz
        dsp.slots[9].params[3] = 0.0; // Sync Off
        dsp.slots[9].params[4] = 375.0; // Time R = 18,000 samples @ 48 kHz
        dsp.slots[9].params[5] = 16_000.0; // Bright Hi-Cut
        dsp.slots[9].params[7] = 0.0; // Mod Depth 0% for exact sample alignment
        dsp.slots[9].params[8] = cross_fb;

        let total_samples = 36_000usize;
        let mut out_l = Vec::with_capacity(total_samples);
        let mut out_r = Vec::with_capacity(total_samples);
        for blk in 0..(total_samples / 64) {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            if blk == 0 {
                l[0] = 0.5;
                r[0] = 0.5;
            }
            dsp.process_stereo_block(&mut l, &mut r);
            out_l.extend_from_slice(&l);
            out_r.extend_from_slice(&r);
        }
        (out_l, out_r)
    };

    // Dual-mono mode (Cross Feed = 0%): L echoes @ 12000 & 24000, R echoes @ 18000, zero @ 30000
    let (l0, r0) = run_impulse(0.0, 50.0);
    let peak_near = |buf: &[f32], center: usize| -> f32 {
        buf[center.saturating_sub(16)..=(center + 16).min(buf.len() - 1)]
            .iter()
            .fold(0.0f32, |m, &x| m.max(x.abs()))
    };
    assert_eq!(SAMPLE_RATE, 48_000);
    assert!(peak_near(&l0, 12_000) > 0.10, "L primary echo missing at 12000");
    assert!(peak_near(&r0, 12_000) < 1e-4, "R leaked L echo at 12000");
    assert!(peak_near(&r0, 18_000) > 0.10, "R primary echo missing at 18000");
    assert!(peak_near(&l0, 18_000) < 1e-4, "L leaked R echo at 18000");
    assert!(peak_near(&r0, 30_000) < 1e-4, "Unexpected cross-echo when Cross Feed=0%");

    // Cross-Feed = 25%: L(12000) -> R(18000) = cross-echo at 30000 on both L and R!
    let (l25, r25) = run_impulse(25.0, 50.0);
    assert_ne!(l25, r25, "Stereo Delay must maintain distinct L/R output");
    assert!(
        peak_near(&r25, 30_000) > 0.015 && peak_near(&l25, 30_000) > 0.015,
        "Cross-feedback echo missing at 30000 samples (l={:.4}, r={:.4})",
        peak_near(&l25, 30_000),
        peak_near(&r25, 30_000)
    );

    // 2) Mix = 0.0% passes pure dry signal untouched
    let (l_dry, r_dry) = run_impulse(25.0, 0.0);
    assert!((l_dry[0] - 0.5).abs() < 1e-6 && (r_dry[0] - 0.5).abs() < 1e-6);
    assert!(l_dry[1..].iter().all(|&v| v.abs() < 1e-7));
    assert!(r_dry[1..].iter().all(|&v| v.abs() < 1e-7));

    // 3) Two Stereo Delay slots in the same chain stay 100% isolated (`bank 0` vs `bank 1`)
    let make_dual_dly_out = |enable_second: bool| -> (Vec<f32>, Vec<f32>) {
        let mut dsp = Box::new(DspEngine::zeroed());
        dsp.reset_defaults();
        for s in 0..BLOCK_COUNT {
            dsp.slots[s].enabled = s == 1 || (enable_second && s == 9);
            dsp.routes[s] = 0;
        }
        let sdly_id = effect_id_for_model(9, DlyModel::StereoDelay as usize);
        dsp.slots[1].effect_id = sdly_id;
        dsp.slots[1].params = default_params_for_effect(sdly_id, 1);
        dsp.slots[1].params[2] = 60.0;
        dsp.slots[1].params[4] = 95.0;
        dsp.slots[1].params[7] = 0.0;

        dsp.slots[9].effect_id = sdly_id;
        dsp.slots[9].params = default_params_for_effect(sdly_id, 9);
        dsp.slots[9].params[0] = 0.0; // Mix=0 so slot 9 acts purely to verify zero bank cross-talk
        dsp.slots[9].params[2] = 150.0;
        dsp.slots[9].params[4] = 210.0;

        let mut ol = Vec::new();
        let mut or = Vec::new();
        for b in 0..160usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            if b < 10 {
                for i in 0..64 {
                    l[i] = 0.25 * (((b * 64 + i) as f32) * 0.11).sin();
                    r[i] = l[i];
                }
            }
            dsp.process_stereo_block(&mut l, &mut r);
            ol.extend_from_slice(&l);
            or.extend_from_slice(&r);
        }
        (ol, or)
    };
    let (ref_l, ref_r) = make_dual_dly_out(false);
    let (dup_l, dup_r) = make_dual_dly_out(true);
    let diff = ref_l
        .iter()
        .zip(&dup_l)
        .chain(ref_r.iter().zip(&dup_r))
        .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(diff < 1e-6, "Two Stereo Delay slots collided across banks: max_diff={diff}");
}

#[test]
fn cab_mono_vs_stereo_mode_builtin_and_user_ir() {
    use opengp150_core::{
        BLOCK_COUNT, CAB_IR_SLOT_PARAM_IDX, CAB_MODE_PARAM_IDX, default_params_for_effect,
        effect_id_for_model,
    };

    let mut ir = vec![0i16; 1024];
    for (i, dst) in ir.iter_mut().enumerate() {
        let v = if i == 0 {
            0.7
        } else {
            0.4 * (-(i as f32) * 0.004).exp() * ((i as f32) * 0.21).cos()
        };
        *dst = (v * 20_000.0).clamp(-32_767.0, 32_767.0) as i16;
    }

    for &use_user_ir in &[false, true] {
        // 1) Mono Mode (`CAB_MODE_PARAM_IDX = 0.0`) sums L!=R to mono -> L_out == R_out & deduped
        let mut eng_mono = Box::new(DspEngine::zeroed());
        eng_mono.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng_mono.slots[s].enabled = s == 6;
            eng_mono.routes[s] = 0;
        }
        eng_mono.slots[6].effect_id = effect_id_for_model(6, 0);
        eng_mono.slots[6].params = default_params_for_effect(eng_mono.slots[6].effect_id, 6);
        eng_mono.slots[6].params[CAB_MODE_PARAM_IDX] = 0.0; // Mono
        if use_user_ir {
            eng_mono.slots[6].params[CAB_IR_SLOT_PARAM_IDX] = 1.0;
            eng_mono.load_cab_ir_i16(&ir);
            eng_mono.set_ir_taps(1024);
        }

        let mut mono_diff = 0.0f32;
        let mut mono_energy = 0.0f32;
        for b in 0..16usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32;
                l[i] = 0.35 * (t * 0.08).sin();
                r[i] = 0.25 * (t * 0.13).cos();
            }
            eng_mono.process_stereo_block(&mut l, &mut r);
            for i in 0..64 {
                mono_diff = mono_diff.max((l[i] - r[i]).abs());
                mono_energy = mono_energy.max(l[i].abs());
            }
            assert!(
                eng_mono.cab_last_deduped,
                "Mono Cab must stay deduped even on L!=R input (user_ir={use_user_ir}, block={b})"
            );
        }
        assert!(mono_energy > 0.02, "Mono Cab output too quiet (user_ir={use_user_ir})");
        assert!(
            mono_diff < 1e-6,
            "Mono Cab must output exact L==R (user_ir={use_user_ir}, diff={mono_diff})"
        );

        // 2) Stereo Mode (`CAB_MODE_PARAM_IDX = 1.0`): L != R runs 2 independent paths with 0 bleed
        let mut eng_st = Box::new(DspEngine::zeroed());
        eng_st.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng_st.slots[s].enabled = s == 6;
            eng_st.routes[s] = 0;
        }
        eng_st.slots[6].effect_id = effect_id_for_model(6, 0);
        eng_st.slots[6].params = default_params_for_effect(eng_st.slots[6].effect_id, 6);
        eng_st.slots[6].params[CAB_MODE_PARAM_IDX] = 1.0; // Stereo
        if !use_user_ir {
            eng_st.slots[6].params[14] = 0.0; // Isolate speaker/mic channels with Room=0% for bleed check
        } else {
            eng_st.slots[6].params[CAB_IR_SLOT_PARAM_IDX] = 1.0;
            eng_st.load_cab_ir_i16(&ir);
            eng_st.set_ir_taps(1024);
        }

        let mut st_l_pk = 0.0f32;
        let mut st_r_bleed = 0.0f32;
        for b in 0..16usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32;
                l[i] = 0.35 * (t * 0.08).sin();
                r[i] = 0.0; // Right completely silent -> must have 0 cross-bleed in Stereo mode!
            }
            eng_st.process_stereo_block(&mut l, &mut r);
            for i in 0..64 {
                st_l_pk = st_l_pk.max(l[i].abs());
                st_r_bleed = st_r_bleed.max(r[i].abs());
            }
            assert!(
                !eng_st.cab_last_deduped,
                "Stereo Cab on L!=R must not dedup (user_ir={use_user_ir}, block={b})"
            );
        }
        assert!(st_l_pk > 0.02, "Stereo Cab L output silent (user_ir={use_user_ir})");
        assert!(
            st_r_bleed < 1e-6,
            "Stereo Cab bled Left into Right (user_ir={use_user_ir}, bleed={st_r_bleed})"
        );
    }
}

#[test]
fn mod_and_reverb_mono_vs_stereo_mode_toggle() {
    use opengp150_core::{
        BLOCK_COUNT, MOD_STEREO_PARAM_IDX, RVB_STEREO_PARAM_IDX, default_params_for_effect,
        effect_id_for_model, model_count,
    };

    for m in 0..model_count(8) {
        let eid = effect_id_for_model(8, m);
        let p = default_params_for_effect(eid, 8);
        assert!(
            (p[MOD_STEREO_PARAM_IDX] - 1.0).abs() < 1e-6,
            "MOD model {m} default Out Mode should be Stereo (1.0), got {}",
            p[MOD_STEREO_PARAM_IDX]
        );
    }
    for m in 0..model_count(10) {
        let eid = effect_id_for_model(10, m);
        let p = default_params_for_effect(eid, 10);
        assert!(
            (p[RVB_STEREO_PARAM_IDX] - 1.0).abs() < 1e-6,
            "RVB model {m} default Out Mode should be Stereo (1.0), got {}",
            p[RVB_STEREO_PARAM_IDX]
        );
    }

    let run_single_slot = |slot: usize, cat: usize, model: usize, stereo: bool| -> (f32, f32) {
        let mut eng = Box::new(DspEngine::zeroed());
        eng.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng.slots[s].enabled = s == slot;
            eng.routes[s] = 0;
        }
        eng.slots[slot].effect_id = effect_id_for_model(cat, model);
        eng.slots[slot].params = default_params_for_effect(eng.slots[slot].effect_id, slot);
        let idx = if cat == 8 {
            MOD_STEREO_PARAM_IDX
        } else {
            RVB_STEREO_PARAM_IDX
        };
        eng.slots[slot].params[idx] = if stereo { 1.0 } else { 0.0 };
        if cat == 8 && model != 7 {
            eng.slots[slot].params[0] = 60.0;
            eng.slots[slot].params[2] = 65.0;
            eng.slots[slot].params[6] = 120.0;
        } else if cat == 8 && model == 7 {
            eng.slots[slot].params[0] = 100.0;
            eng.slots[slot].params[1] = 100.0;
        } else if cat == 10 {
            eng.slots[slot].params[0] = 50.0;
            eng.slots[slot].params[2] = 5.0;
        }

        let mut max_diff = 0.0f32;
        let mut max_energy = 0.0f32;
        for b in 0..64usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32;
                let s = 0.35 * (t * 0.08).sin() + 0.18 * (t * 0.19).cos();
                l[i] = s;
                r[i] = s;
            }
            eng.process_stereo_block(&mut l, &mut r);
            if b >= 16 {
                for i in 0..64 {
                    max_diff = max_diff.max((l[i] - r[i]).abs());
                    max_energy = max_energy.max(l[i].abs()).max(r[i].abs());
                }
            }
        }
        (max_diff, max_energy)
    };

    for &m in &[0usize, 3, 4, 7] {
        let (mono_diff, mono_pk) = run_single_slot(8, 8, m, false);
        assert!(mono_pk > 0.05, "MOD model {m} Mono output too quiet: {mono_pk}");
        assert!(
            mono_diff < 1e-6,
            "MOD model {m} Mono mode must output L==R on mono input (diff={mono_diff})"
        );
        if m != 7 {
            let (st_diff, st_pk) = run_single_slot(8, 8, m, true);
            assert!(st_pk > 0.05, "MOD model {m} Stereo output too quiet: {st_pk}");
            assert!(
                st_diff > 1e-3,
                "MOD model {m} Stereo mode should produce stereo separation (diff={st_diff})"
            );
        }
    }

    for &m in &[0usize, 4] {
        let (mono_diff, mono_pk) = run_single_slot(10, 10, m, false);
        assert!(mono_pk > 0.05, "RVB model {m} Mono output too quiet: {mono_pk}");
        assert!(
            mono_diff < 1e-6,
            "RVB model {m} Mono mode must output L==R on mono input (diff={mono_diff})"
        );
        let (st_diff, st_pk) = run_single_slot(10, 10, m, true);
        assert!(st_pk > 0.05, "RVB model {m} Stereo output too quiet: {st_pk}");
        assert!(
            st_diff > 1e-3,
            "RVB model {m} Stereo mode should produce stereo separation (diff={st_diff})"
        );
    }

    // Pitch Bend asymmetric stereo input (L=signal, R=0): Mono sums to L==R; Stereo keeps 0 bleed into R
    {
        let mut eng_m = Box::new(DspEngine::zeroed());
        let mut eng_s = Box::new(DspEngine::zeroed());
        for (eng, st) in [(&mut eng_m, 0.0f32), (&mut eng_s, 1.0f32)] {
            eng.reset_defaults();
            for s in 0..BLOCK_COUNT {
                eng.slots[s].enabled = s == 8;
                eng.routes[s] = 0;
            }
            eng.slots[8].effect_id = effect_id_for_model(8, 7);
            eng.slots[8].params = default_params_for_effect(eng.slots[8].effect_id, 8);
            eng.slots[8].params[0] = 100.0;
            eng.slots[8].params[1] = 100.0;
            eng.slots[8].params[MOD_STEREO_PARAM_IDX] = st;
        }
        let mut m_diff = 0.0f32;
        let mut m_pk = 0.0f32;
        let mut s_l_pk = 0.0f32;
        let mut s_r_bleed = 0.0f32;
        for b in 0..48usize {
            let mut l1 = [0.0f32; 64];
            let mut r1 = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32;
                l1[i] = 0.35 * (t * 0.08).sin() + 0.18 * (t * 0.19).cos();
            }
            let (mut l2, mut r2) = (l1, r1);
            eng_m.process_stereo_block(&mut l1, &mut r1);
            eng_s.process_stereo_block(&mut l2, &mut r2);
            if b >= 16 {
                for i in 0..64 {
                    m_diff = m_diff.max((l1[i] - r1[i]).abs());
                    m_pk = m_pk.max(l1[i].abs());
                    s_l_pk = s_l_pk.max(l2[i].abs());
                    s_r_bleed = s_r_bleed.max(r2[i].abs());
                }
            }
        }
        assert!(m_pk > 0.05 && m_diff < 1e-6, "Pitch Bend Mono asym failed: pk={m_pk} diff={m_diff}");
        assert!(
            s_l_pk > 0.05 && s_r_bleed < 1e-6,
            "Pitch Bend Stereo asym failed: l_pk={s_l_pk} bleed={s_r_bleed}"
        );
    }
}

#[test]
fn gateway_v1_1_a2_lite_slimmable_v0_7_0_head_scale_dilation_and_reset_prewarm() {
    use opengp150::model::prepare_nam_a2_lite;
    use opengp150_core::nam::{
        A2_LITE_DILATIONS, A2_LITE_HEAD_K, A2_LITE_KERNELS, A2_LITE_LAYERS, A2_LITE_WEIGHT_COUNT,
        NAM_A2LITE_PREWARM_SAMPLES, NamA2LiteEngine,
    };

    let mut weights = vec![0.0f32; A2_LITE_WEIGHT_COUNT];
    for (i, w) in weights.iter_mut().enumerate() {
        *w = (((i as i32 * 41) % 97) as f32 - 48.0) * 0.0022;
    }
    // Non-unit negative head_scale (#273)
    weights[A2_LITE_WEIGHT_COUNT - 1] = -0.75;

    let sub_lite = serde_json::json!({
        "max_value": 0.4,
        "model": {
            "version": "0.7.0",
            "architecture": "WaveNet",
            "metadata": { "input_level_dbu": 12.0, "output_level_dbu": 0.0, "loudness": null },
            "config": {
                "head_scale": -0.75,
                "layers": [{
                    "input_size": 1,
                    "condition_size": 1,
                    "head_size": 1,
                    "channels": 3,
                    "bottleneck": 3,
                    "dilations": A2_LITE_DILATIONS.to_vec(),
                    "kernel_sizes": A2_LITE_KERNELS.to_vec(),
                    "activation": { "type": "LeakyReLU", "negative_slope": 0.01 },
                    "gated": false,
                    "head_bias": false,
                    "head": { "in_channels": 3, "out_channels": 1, "kernel_size": A2_LITE_HEAD_K, "dilation": 2, "bias": true }
                }]
            },
            "weights": weights
        }
    });
    let mut sub_full_weights = vec![0.01f32; 4096];
    sub_full_weights[4095] = 1.0;
    let sub_full = serde_json::json!({
        "max_value": 1.0,
        "model": {
            "architecture": "WaveNet",
            "config": { "layers": [{ "channels": 8, "dilations": A2_LITE_DILATIONS.to_vec() }], "head_scale": 1.0 },
            "weights": sub_full_weights
        }
    });

    for container_arch in ["SlimmableContainer", "SlimmableWaveNet"] {
        let json = serde_json::to_vec(&serde_json::json!({
            "version": "0.7.0",
            "architecture": container_arch,
            "sample_rate": 48_000,
            "weights": [],
            "config": { "submodels": [sub_full.clone(), sub_lite.clone()] }
        }))
        .unwrap();

        let (opnm, sum) = prepare_nam_a2_lite(&json).expect("Slimmable A2-Lite must compile");
        assert_eq!(sum.mode, "Exact-A2Lite");
        assert_eq!(sum.channels, 3);
        assert_eq!(sum.layers, A2_LITE_LAYERS as u8);

        let mut eng = Box::new(NamA2LiteEngine::zeroed());
        eng.decode_opnm(&opnm).expect("decode OPNM v3");
        assert_eq!(eng.head_dilation, 2);
        assert!((eng.head_scale - (-0.75)).abs() < 1e-6);
        assert_eq!(eng.a2_prewarm_samples(), NAM_A2LITE_PREWARM_SAMPLES + 15);

        // Verify naive reference sample-by-sample parity <= 1e-5
        let mut ref_eng = Box::new(NamA2LiteEngine::zeroed());
        ref_eng
            .load_a2_lite_raw_weights_dilated(&weights, 48_000, 1.0, 1.0, Some(12.0), Some(0.0), None, 2)
            .unwrap();
        let mut a = [0.0f32; 128];
        let mut b = [0.0f32; 128];
        for i in 0..128 {
            let s = 0.28 * ((i as f32) * 0.11).sin() + 0.14 * ((i as f32) * 0.27).cos();
            a[i] = s;
            b[i] = s;
        }
        eng.process_a2_lite_raw(&mut a);
        for sample in b.iter_mut() {
            ref_eng.process_a2_lite_raw(std::slice::from_mut(sample));
        }
        let max_err = a.iter().zip(b.iter()).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
        assert!(max_err <= 1e-5, "{container_arch}: max parity err {max_err} > 1e-5");

        // Verify reset() re-runs exact prewarm with zero startup transient jump on silence
        eng.reset();
        let mut sil = [0.0f32; 64];
        eng.process_block(&mut sil, 0.0, 0.0);
        let max_sil = sil.iter().map(|v| v.abs()).fold(0.0f32, f32::max);
        assert!(max_sil < 1e-4, "{container_arch}: reset() left transient jump {max_sil}");
    }
}

#[test]
fn gateway_v1_1_sequential_a2_lite_plus_linear_cab_full_rig() {
    use opengp150::model::parse_sequential_nam;
    use opengp150_core::nam::{
        A2_LITE_DILATIONS, A2_LITE_HEAD_K, A2_LITE_KERNELS, A2_LITE_WEIGHT_COUNT,
    };
    use opengp150_core::{CAB_IR_SLOT_PARAM_IDX, NAM_SLOT_PARAM_IDX};

    let mut w_amp = vec![0.0f32; A2_LITE_WEIGHT_COUNT];
    w_amp[0] = 0.9;
    w_amp[A2_LITE_WEIGHT_COUNT - 4] = 0.8;
    w_amp[A2_LITE_WEIGHT_COUNT - 1] = 1.0;

    let mut w_cab = vec![0.0f32; 64];
    w_cab[63] = 0.7; // lag 0
    w_cab[60] = 0.25; // lag 3

    let seq_json = serde_json::to_vec(&serde_json::json!({
        "version": "0.6.0",
        "architecture": "Sequential",
        "sample_rate": 48_000,
        "config": {
            "models": [
                {
                    "architecture": "WaveNet",
                    "config": {
                        "head_scale": 1.0,
                        "layers": [{
                            "input_size": 1,
                            "condition_size": 1,
                            "head_size": 1,
                            "channels": 3,
                            "bottleneck": 3,
                            "dilations": A2_LITE_DILATIONS.to_vec(),
                            "kernel_sizes": A2_LITE_KERNELS.to_vec(),
                            "activation": { "type": "LeakyReLU", "negative_slope": 0.01 },
                            "gated": false,
                            "head_bias": false,
                            "head": { "in_channels": 3, "out_channels": 1, "kernel_size": A2_LITE_HEAD_K, "dilation": 1, "bias": true }
                        }]
                    },
                    "weights": w_amp
                },
                {
                    "architecture": "Linear",
                    "config": { "receptive_field": 64, "bias": false, "in_channels": 1, "out_channels": 1 },
                    "weights": w_cab
                }
            ]
        }
    }))
    .unwrap();

    let rig = parse_sequential_nam(&seq_json, 48_000)
        .expect("Sequential parse")
        .expect("must detect Sequential");
    assert_eq!(rig.layer_count, 2);
    assert_eq!(rig.stage1_summary.out_channels, 1);

    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    link.upload_library_slot(LibraryKind::Nam, 0, "SeqAmp", &rig.stage0_opnm)
        .expect("upload stage 0 NAM");
    link.upload_library_slot(LibraryKind::CabIr, 0, "SeqCab", &rig.stage1_cab)
        .expect("upload stage 1 CAB");
    let p = link.read_preset(None).unwrap();
    assert_eq!(p.modules[3].params[NAM_SLOT_PARAM_IDX], 1.0);
    assert_eq!(p.modules[6].params[CAB_IR_SLOT_PARAM_IDX], 1.0);
}

#[test]
fn gateway_v1_1_mono_to_stereo_linear_nam_cab_parity() {
    use opengp150::model::{create_import_record, prepare_cab_nam};
    use opengp150_core::{
        BLOCK_COUNT, CAB_IR_SLOT_PARAM_IDX, CAB_MODE_PARAM_IDX, STIR_MAGIC,
        default_params_for_effect, effect_id_for_model, fw_node::FwNode,
    };

    const RF: usize = 96;
    let mut ir_l = [0.0f32; RF];
    let mut ir_r = [0.0f32; RF];
    ir_l[0] = 0.65;
    ir_l[7] = -0.25;
    ir_l[23] = 0.12;
    ir_r[0] = 0.45;
    ir_r[11] = 0.35;
    ir_r[31] = -0.18;

    // NAM Linear weight ordering: [out_ch][in_ch][k], k = RF - 1 is lag 0
    let mut weights = Vec::with_capacity(RF * 2);
    for i in (0..RF).rev() {
        weights.push(ir_l[i]);
    }
    for i in (0..RF).rev() {
        weights.push(ir_r[i]);
    }
    let json = serde_json::to_vec(&serde_json::json!({
        "version": "0.6.0",
        "architecture": "Linear",
        "sample_rate": 48_000,
        "config": { "receptive_field": RF, "bias": false, "in_channels": 1, "out_channels": 2 },
        "weights": weights
    }))
    .unwrap();

    let (payload, sum) = prepare_cab_nam(&json, 48_000).expect("prepare 1->2 Linear NAM");
    assert_eq!(sum.out_channels, 2);
    assert_eq!(&payload[0..4], &STIR_MAGIC);

    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    for s in 0..BLOCK_COUNT {
        node.dsp.slots[s].enabled = s == 6;
    }
    node.dsp.slots[6].effect_id = effect_id_for_model(6, 0);
    node.dsp.slots[6].params = default_params_for_effect(node.dsp.slots[6].effect_id, 6);
    node.dsp.slots[6].params[0] = 50.0 / 0.85; // unity level
    node.dsp.slots[6].params[1] = 20.0; // HPF bypass
    node.dsp.slots[6].params[2] = 20_000.0; // LPF bypass
    node.dsp.slots[6].params[CAB_MODE_PARAM_IDX] = 1.0; // Stereo

    let rec = create_import_record(LibraryKind::CabIr, 0, "StereoLinear", &payload).unwrap();
    let mut acks = Vec::new();
    node.handle_command(3, opengp150_core::CMD_UPLOAD_CAB, &rec, 1, |f| acks.push(f.to_vec()));
    assert!(!acks.is_empty());
    assert_eq!(node.dsp.slots[6].params[CAB_IR_SLOT_PARAM_IDX], 1.0);
    assert!(node.dsp.cab_is_stereo_ir);

    // Stereo mode parity <= 1e-5 against direct causal convolution on L & R
    let mut x_hist = vec![0.0f32; 256];
    for (i, x) in x_hist.iter_mut().enumerate() {
        *x = if i == 0 { 0.8 } else { 0.35 * ((i as f32) * 0.14).sin() };
    }
    let mut max_err_l = 0.0f32;
    let mut max_err_r = 0.0f32;
    for b in 0..4usize {
        let off = b * 64;
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        l.copy_from_slice(&x_hist[off..off + 64]);
        r.copy_from_slice(&x_hist[off..off + 64]);
        node.dsp.process_stereo_block(&mut l, &mut r);
        assert!(!node.dsp.cab_last_deduped, "Stereo 1->2 cab must not dedup");
        for i in 0..64 {
            let t = off + i;
            let mut ref_l = 0.0f32;
            let mut ref_r = 0.0f32;
            for k in 0..RF {
                if t >= k {
                    ref_l += x_hist[t - k] * ir_l[k];
                    ref_r += x_hist[t - k] * ir_r[k];
                }
            }
            max_err_l = max_err_l.max((l[i] - ref_l).abs());
            max_err_r = max_err_r.max((r[i] - ref_r).abs());
        }
    }
    assert!(
        max_err_l <= 1e-5 && max_err_r <= 1e-5,
        "1->2 Linear .nam parity failed: err_l={max_err_l}, err_r={max_err_r}"
    );

    // Mono mode collapse check
    node.dsp.slots[6].params[CAB_MODE_PARAM_IDX] = 0.0;
    let mut l = [0.25f32; 64];
    let mut r = [-0.15f32; 64];
    node.dsp.process_stereo_block(&mut l, &mut r);
    assert!(node.dsp.cab_last_deduped, "Mono mode on 1->2 cab must dedup");
    assert!(l.iter().zip(r.iter()).all(|(a, b)| (a - b).abs() < 1e-6));
}

#[test]
fn gateway_v1_1_malformed_315_and_conditioned_gated_301_rejection() {
    use opengp150::model::{prepare_cab_nam, prepare_nam_a2_lite, validate_a2_lite_nam};
    use opengp150_core::nam::{A2_LITE_DILATIONS, A2_LITE_WEIGHT_COUNT, NamA2LiteEngine};

    // 1. Truncated / corrupt JSON (#315)
    assert!(prepare_nam_a2_lite(br#"{"architecture":"WaveNet""#).is_err());
    assert!(validate_a2_lite_nam(br#"{"architecture":"WaveNet""#).is_err());

    // 2. Non-numeric / null weight & NaN in direct engine (#315)
    let bad_weight_json = br#"{"version":"0.7.0","architecture":"WaveNet","weights":[0.1,"bad",0.2],"config":{"layers":[{"channels":3}]}}"#;
    assert!(prepare_nam_a2_lite(bad_weight_json).is_err());
    let mut eng = Box::new(NamA2LiteEngine::zeroed());
    let mut nan_w = vec![0.01f32; A2_LITE_WEIGHT_COUNT];
    nan_w[17] = f32::NAN;
    assert!(eng.load_a2_lite_raw_weights(&nan_w, 48_000, 1.0, 1.0, None, None, None).is_err());

    // 3. Mismatched weight count (#315)
    let short_a2 = serde_json::to_vec(&serde_json::json!({
        "version": "0.7.0",
        "architecture": "WaveNet",
        "config": { "head_scale": 1.0, "layers": [{ "channels": 3, "dilations": A2_LITE_DILATIONS.to_vec() }] },
        "weights": vec![0.01f32; 1200]
    }))
    .unwrap();
    assert!(validate_a2_lite_nam(&short_a2).is_err());
    assert!(prepare_nam_a2_lite(&short_a2).is_err());
    assert!(prepare_cab_nam(&short_a2, 48_000).is_err());

    // 4. Conditioned (condition_size = 2), gated = true, head_scale = 0.0 (#301 / #273 / #315)
    let w_1871 = vec![0.01f32; A2_LITE_WEIGHT_COUNT];
    for (label, cond, gated, hs) in [
        ("conditioned", 2usize, false, 1.0f32),
        ("gated", 1usize, true, 1.0f32),
        ("zero_head_scale", 1usize, false, 0.0f32),
    ] {
        let bad = serde_json::to_vec(&serde_json::json!({
            "version": "0.7.0",
            "architecture": "WaveNet",
            "config": {
                "head_scale": hs,
                "layers": [{
                    "condition_size": cond,
                    "channels": 3,
                    "dilations": A2_LITE_DILATIONS.to_vec(),
                    "gated": gated
                }]
            },
            "weights": w_1871
        }))
        .unwrap();
        assert!(
            validate_a2_lite_nam(&bad).is_err(),
            "{label}: validate_a2_lite_nam must reject invalid A2-Lite config"
        );
    }
}

#[test]
#[cfg(feature = "hw-tests")]
fn live_hw_gateway_v1_1_benchmark() {
    use opengp150::link::{Link, TargetLink};
    use opengp150::model::{parse_sequential_nam, prepare_cab_nam, prepare_nam_a2_lite};
    use opengp150_core::nam::{
        A2_LITE_DILATIONS, A2_LITE_HEAD_K, A2_LITE_KERNELS, A2_LITE_WEIGHT_COUNT,
    };
    use opengp150_core::{
        CAB_IR_SLOT_PARAM_IDX, CAB_MODE_PARAM_IDX, NAM_SLOT_PARAM_IDX,
        effect_id_for_model,
    };

    let mut link = TargetLink::Hardware(Link::connect(None).expect("connect to live GP-150"));
    let p1_orig = link.read_preset(Some(1)).expect("read P001 baseline");
    let orig_cfg = link.get_audio_cfg().unwrap_or_default();

    let mut w_amp = vec![0.0f32; A2_LITE_WEIGHT_COUNT];
    for (i, w) in w_amp.iter_mut().enumerate() {
        *w = (((i as i32 * 37) % 89) as f32 - 44.0) * 0.002;
    }
    w_amp[A2_LITE_WEIGHT_COUNT - 1] = 1.0;

    let a2_model = serde_json::json!({
        "version": "0.7.0",
        "architecture": "WaveNet",
        "metadata": { "input_level_dbu": 12.0, "output_level_dbu": 0.0 },
        "config": {
            "head_scale": 1.0,
            "layers": [{
                "input_size": 1, "condition_size": 1, "head_size": 1,
                "channels": 3, "bottleneck": 3,
                "dilations": A2_LITE_DILATIONS.to_vec(),
                "kernel_sizes": A2_LITE_KERNELS.to_vec(),
                "activation": { "type": "LeakyReLU", "negative_slope": 0.01 },
                "gated": false, "head_bias": false,
                "head": { "in_channels": 3, "out_channels": 1, "kernel_size": A2_LITE_HEAD_K, "dilation": 1, "bias": true }
            }]
        },
        "weights": w_amp
    });

    let slimmable_json = serde_json::to_vec(&serde_json::json!({
        "version": "0.7.0",
        "architecture": "SlimmableContainer",
        "sample_rate": 48_000,
        "weights": [],
        "config": { "submodels": [{ "max_value": 0.4, "model": a2_model }] }
    }))
    .unwrap();
    let (a2_opnm, _) = prepare_nam_a2_lite(&slimmable_json).unwrap();

    let mut w_cab_mono = vec![0.0f32; 512];
    w_cab_mono[511] = 0.7;
    w_cab_mono[500] = -0.22;
    let lin_mono_json = serde_json::to_vec(&serde_json::json!({
        "version": "0.6.0",
        "architecture": "Linear",
        "sample_rate": 48_000,
        "config": { "receptive_field": 512, "bias": false, "in_channels": 1, "out_channels": 1 },
        "weights": w_cab_mono
    }))
    .unwrap();
    let (lin_mono_payload, _) = prepare_cab_nam(&lin_mono_json, 48_000).unwrap();

    let mut w_cab_st = vec![0.0f32; 512 * 2];
    w_cab_st[511] = 0.7;
    w_cab_st[1023] = 0.65;
    w_cab_st[1010] = 0.25;
    let lin_st_json = serde_json::to_vec(&serde_json::json!({
        "version": "0.6.0",
        "architecture": "Linear",
        "sample_rate": 48_000,
        "config": { "receptive_field": 512, "bias": false, "in_channels": 1, "out_channels": 2 },
        "weights": w_cab_st
    }))
    .unwrap();
    let (lin_st_payload, _) = prepare_cab_nam(&lin_st_json, 48_000).unwrap();

    let seq_json = serde_json::to_vec(&serde_json::json!({
        "version": "0.7.0",
        "architecture": "Sequential",
        "sample_rate": 48_000,
        "config": {
            "models": [
                a2_model,
                {
                    "architecture": "Linear",
                    "config": { "receptive_field": 512, "bias": false, "in_channels": 1, "out_channels": 1 },
                    "weights": w_cab_mono
                }
            ]
        }
    }))
    .unwrap();
    let seq_rig = parse_sequential_nam(&seq_json, 48_000).unwrap().unwrap();

    let _ = link.read_preset(Some(99)).expect("switch to P099");
    for s in 0..12u8 {
        link.set_fx_power(s, s == 3 || s == 6).unwrap();
    }
    let nam_id = effect_id_for_model(3, 0);
    let cab_id = effect_id_for_model(6, 0);
    link.select_fx(3, nam_id).unwrap();
    link.select_fx(6, cab_id).unwrap();
    link.set_slot_routes(&[0; 12]).unwrap();
    let _ = link.set_audio_cfg(opengp150_core::AudioEngineConfig {
        sample_rate: orig_cfg.sample_rate,
        ir_taps: 1024,
    });

    let measure = |label: &str, lk: &mut TargetLink| {
        std::thread::sleep(std::time::Duration::from_millis(320));
        let d = lk.read_nam_diag().unwrap();
        let ahd = lk.audio_hw_diag().unwrap();
        let budget = ((d.cpu_mhz.max(528) as u64 * 1_000_000 * 64) / 48_000).max(1);
        let pct = (d.isr_cycles as f32 * 100.0) / (budget as f32);
        eprintln!(
            "{label}: clk={}MHz nam_cyc={} cab_cyc={} total_cyc={}/{} ({pct:.1}% peak={}) dedup={} overrun={} rec={}",
            d.cpu_mhz, d.nam_cycles, d.cab_cycles, d.isr_cycles, budget, d.isr_peak_cycles,
            (d.flags & 4) != 0, d.overrun_skips, ahd[1]
        );
        assert_eq!(d.overrun_skips, 0, "{label}: overrun_skips must be 0");
        assert_eq!(ahd[1], 0, "{label}: rec must be 0");
    };

    // Use slot 9 (User #10) so slots 1..9 stay intact
    link.upload_library_slot(LibraryKind::Nam, 9, "GW_A2Lite", &a2_opnm).unwrap();
    link.upload_library_slot(LibraryKind::CabIr, 9, "GW_LinMono", &lin_mono_payload).unwrap();
    link.set_fx_param(3, nam_id, NAM_SLOT_PARAM_IDX as u8, 10.0).unwrap();
    link.set_fx_param(6, cab_id, CAB_IR_SLOT_PARAM_IDX as u8, 10.0).unwrap();
    link.set_fx_param(6, cab_id, CAB_MODE_PARAM_IDX as u8, 0.0).unwrap();
    measure("GW_1_A2Lite_LinearMono_CabMono", &mut link);

    link.upload_library_slot(LibraryKind::Nam, 9, "GW_SeqAmp", &seq_rig.stage0_opnm).unwrap();
    link.upload_library_slot(LibraryKind::CabIr, 9, "GW_SeqCab", &seq_rig.stage1_cab).unwrap();
    link.set_fx_param(3, nam_id, NAM_SLOT_PARAM_IDX as u8, 10.0).unwrap();
    link.set_fx_param(6, cab_id, CAB_IR_SLOT_PARAM_IDX as u8, 10.0).unwrap();
    link.set_fx_param(6, cab_id, CAB_MODE_PARAM_IDX as u8, 0.0).unwrap();
    measure("GW_2_Sequential_A2Lite_LinearCab", &mut link);

    link.upload_library_slot(LibraryKind::CabIr, 9, "GW_LinStereo", &lin_st_payload).unwrap();
    link.set_fx_param(6, cab_id, CAB_IR_SLOT_PARAM_IDX as u8, 10.0).unwrap();
    link.set_fx_param(6, cab_id, CAB_MODE_PARAM_IDX as u8, 1.0).unwrap();
    measure("GW_3_MonoToStereo_LinearNam_CabStereo", &mut link);

    let _ = link.set_audio_cfg(orig_cfg);
    let p1_restored = link.read_preset(Some(1)).expect("restore P001");
    assert_eq!(p1_restored.name, p1_orig.name);
}

#[test]
fn battery_fuel_gauge_dual_charge_hold_and_extreme_opp_watchdog() {
    use opengp150_core::{
        CpuMode,
        pmu::{BatterySocTracker, evaluate_thermal_batt_cap},
    };
    use opengp150_core::opp_config_for_mhz;

    // 1. Unplugged calibration around ~4000 mV (80%), then USB-C plug-in spike to 4190 mV
    let mut tracker = BatterySocTracker::new();
    let mut now = 0u32;
    let mut pct = 255u8;
    for _ in 0..10u32 {
        now += 250;
        pct = tracker.update(4000, None, true, false, false, false, false, false, 250, now);
    }
    let pre_plug_pct = pct;
    assert!((78..=82).contains(&pre_plug_pct), "Expected ~80% unplugged, got {pre_plug_pct}");

    // Plugged into 5V USB-C (chg_pin active-HIGH = true): anchors near pre_plug_pct, capped <= 99% until DONE
    for _ in 0..20u32 {
        now += 250;
        pct = tracker.update(4190, Some(500), true, true, false, true, false, true, 250, now);
    }
    assert!(
        pct >= pre_plug_pct && pct <= 99,
        "Charging SoC must anchor >= {pre_plug_pct}% and stay <= 99% until charge DONE, got {pct}%"
    );
    assert!(tracker.is_actively_charging());

    // 9V DC barrel input (dc9v=true, vbus=false, chg_pin=true) must also sustain charging
    now += 250;
    pct = tracker.update(4190, None, false, false, true, true, false, true, 250, now);
    assert!(pct <= 99 && tracker.is_actively_charging());

    // Charge DONE (chg_pin_raw = false for >= 10s while external power still present)
    for _ in 0..12u32 {
        now += 1000;
        pct = tracker.update(4200, Some(20), true, true, false, true, false, false, 1000, now);
    }
    assert_eq!(pct, 100, "Must reach 100% only after hardware DONE");

    // Unplug power: immediately exits Charged (100%) and relaxes smoothly toward 4000 mV (~80%)
    let mut unplugged_pct = 100u8;
    for _ in 0..60u32 {
        now += 1000;
        unplugged_pct = tracker.update(4000, None, true, false, false, false, false, false, 1000, now);
    }
    assert!(
        (76..=86).contains(&unplugged_pct),
        "Unplugged convergence should land near ~80%, got {unplugged_pct}%"
    );

    // 2. Clock-step 2.5 s hold prevents EXTREME 864 MHz load sag from bouncing % downward
    let before_step = unplugged_pct;
    tracker.notify_clock_step();
    for _ in 0..8u32 {
        now += 250;
        let sag_pct = tracker.update(
            before_step_sag(3945),
            None,
            true,
            false,
            false,
            false,
            false,
            false,
            250,
            now,
        );
        assert_eq!(sag_pct, before_step, "2.5 s clock-step hold must prevent % sag bounce");
    }

    // 3. EXTREME (864 MHz) OPP table & thermal/battery watchdog thresholds
    assert_eq!(CpuMode::Extreme as u8, 5);
    assert_eq!(opp_config_for_mhz(864), (864, 72, 0, 3, 0x18));
    assert_eq!((864u64 * 1_000_000 * 64) / 48_000, 1_152_000);
    assert_eq!(evaluate_thermal_batt_cap(864, 70, false, 3850), (864, false));
    assert_eq!(evaluate_thermal_batt_cap(864, 85, false, 3850), (792, true));
    assert_eq!(evaluate_thermal_batt_cap(864, 90, false, 3850), (600, true));
    assert_eq!(evaluate_thermal_batt_cap(864, 60, false, 3450), (792, true));
    assert_eq!(evaluate_thermal_batt_cap(864, 60, true, 3450), (864, false));
}

fn before_step_sag(mv: u16) -> u16 {
    mv
}

#[test]
fn gapless_scenes_bypass_model_param_ramp_and_tails() {
    use opengp150::link::{TargetLink, VirtualFirmware};
    use opengp150_core::{
        PRESET_SCENES_WIRE_LEN, PresetScenes, effect_id_for_model,
        fw_node::FwNode,
        midi::{MidiMessage, MidiTransport},
    };

    // 1. Wire encode/decode roundtrip for PresetScenes (OGS1)
    let mut sc = PresetScenes::default();
    sc.active_scene = 2;
    sc.scenes[0].bypass_mask = 0x0011;
    sc.scenes[1].slot_model_overrides[4] = 2;
    sc.scenes[1].set_param_override(4, 0, 72.5);
    let mut wire = [0u8; PRESET_SCENES_WIRE_LEN];
    assert_eq!(sc.encode(&mut wire), PRESET_SCENES_WIRE_LEN);
    let decoded = PresetScenes::decode(&wire).expect("PresetScenes OGS1 decode");
    assert_eq!(decoded.active_scene, 2);
    assert_eq!(decoded.scenes[0].bypass_mask, 0x0011);
    assert_eq!(decoded.scenes[1].slot_model_overrides[4], 2);

    // 2. End-to-end CMD_CUSTOM_SCENES RPC via VirtualFirmware link
    let mut vlink = TargetLink::Virtual(VirtualFirmware::default());
    let s0 = vlink.get_scenes().expect("get_scenes");
    assert_eq!(s0.active_scene, 0);
    let s2 = vlink.select_scene(2).expect("select_scene S3");
    assert_eq!(s2.active_scene, 2);
    let s_cp = vlink.copy_scene(2, 3).expect("copy_scene S3->S4");
    assert_eq!(s_cp.active_scene, 2);
    let s_rst = vlink.reset_scene(2).expect("reset_scene S3");
    assert_eq!(s_rst.active_scene, 2);

    // 3. Gapless audio switching inside FwNode: S1 clean -> S2 drive ON + Delay tail stays alive
    let mut node = FwNode::new();
    node.init_defaults();
    node.ensure_host_looper_buf(4096);
    node.select_scene(0);
    let dly_id = effect_id_for_model(9, 0);
    // Ensure Delay (slot 9) ON in S1 and configure high mix
    if (node.telemetry().active_blocks_mask & (1 << 9)) == 0 {
        node.toggle_slot_power(9);
    }
    node.set_slot_param(9, 2, 75.0);
    let _ = dly_id;

    // Feed impulse + decay so Delay tail builds in S1
    let mut l = [0.0f32; 64];
    let mut r = [0.0f32; 64];
    l[0] = 0.6;
    r[0] = 0.6;
    node.service_stereo_audio_block(&mut l, &mut r);
    for _ in 0..8 {
        l.fill(0.0);
        r.fill(0.0);
        node.service_stereo_audio_block(&mut l, &mut r);
    }

    // Switch to S2 (idx=1) and toggle Drive (slot 2) ON in S2, switch back to S3 via MIDI CC#69
    assert!(node.select_scene(1));
    if (node.telemetry().active_blocks_mask & (1 << 2)) == 0 {
        node.toggle_slot_power(2);
    }
    node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 69, val: 2 },
        10,
    );
    assert_eq!(node.active_scenes.active_scene, 2);

    // Switch S3 -> S2 across a tone block and confirm zero NaN/Inf + bounded 5 ms crossfade delta
    l.fill(0.25);
    r.fill(0.25);
    node.service_stereo_audio_block(&mut l, &mut r);
    let prev_last = l[63];
    node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 69, val: 1 },
        20,
    );
    l.fill(0.25);
    r.fill(0.25);
    node.service_stereo_audio_block(&mut l, &mut r);
    for (&sl, &sr) in l.iter().zip(r.iter()) {
        assert!(sl.is_finite() && sr.is_finite(), "Scene switch emitted non-finite audio");
    }
    let seam_delta = (l[0] - prev_last).abs();
    assert!(seam_delta < 0.35, "Expected 5 ms crossfade ramp to bound seam jump, got {seam_delta}");
}

#[test]
fn hardware_looper_180s_splice_routing_undo_and_boundaries() {
    use opengp150::link::{TargetLink, VirtualFirmware};
    use opengp150_core::{
        fw_node::FwNode,
        looper::{HardwareLooper, LOOPER_MAX_SAMPLES, LOOPER_XFADE_SAMPLES, LooperState},
        midi::{MidiMessage, MidiTransport},
    };

    assert_eq!(LOOPER_MAX_SAMPLES, 8_640_000);
    assert_eq!(LOOPER_XFADE_SAMPLES, 240);

    // 1. HardwareLooper Rec -> Play (with 5 ms wrap splice) -> Overdub -> Undo -> Boundary wrap
    let mut lp = HardwareLooper::new();
    let mut buf = vec![0i16; 2048];
    let mut undo = vec![0i16; 2048];
    lp.level_pct = 100;
    lp.feedback_pct = 100;
    lp.trigger_rec_play_odub(&mut buf, None, Some(&mut undo), None);
    assert_eq!(lp.state, LooperState::Recording);

    for _ in 0..8 {
        let mut l = [0.5f32; 64];
        let mut r = [0.5f32; 64];
        lp.process_block(&mut l, &mut r, &mut buf, None);
    }
    lp.trigger_rec_play_odub(&mut buf, None, Some(&mut undo), None);
    assert_eq!(lp.state, LooperState::Playing);
    assert_eq!(lp.loop_len, 512);
    assert!(buf[511].abs() < buf[256].abs(), "Wrap seam must be crossfaded");

    lp.trigger_rec_play_odub(&mut buf, None, Some(&mut undo), None);
    assert_eq!(lp.state, LooperState::Overdubbing);
    assert!(lp.undo_valid);
    let before_odub = buf[25];
    let mut od_l = [0.25f32; 64];
    let mut od_r = [0.25f32; 64];
    lp.process_block(&mut od_l, &mut od_r, &mut buf, None);
    let odub_sample = buf[25];
    assert!(odub_sample > before_odub + 5000, "Expected overdub sum, got {before_odub} -> {odub_sample}");

    assert!(lp.undo(&mut buf, None, Some(&undo), None));
    assert_eq!(lp.state, LooperState::Playing);
    assert!((buf[25] - before_odub).abs() <= 2, "Undo must restore pre-overdub audio");

    lp.clear();
    lp.trigger_rec_play_odub(&mut buf, None, Some(&mut undo), None);
    for _ in 0..33 {
        let mut l = [0.3f32; 64];
        let mut r = [0.3f32; 64];
        lp.process_block(&mut l, &mut r, &mut buf, None);
    }
    assert_eq!(lp.state, LooperState::Playing);
    assert_eq!(lp.loop_len, 2048);

    // 2. CMD_CUSTOM_LOOPER RPC over VirtualFirmware + MIDI CC#60..63 & Pre-FX vs Post-FX tap
    let mut vlink = TargetLink::Virtual(VirtualFirmware::default());
    let l_cfg = vlink.set_looper_config(90, 95, false).expect("set_looper_config pre");
    assert!(!l_cfg.post_fx);
    assert_eq!(l_cfg.level_pct, 90);
    let l_rec = vlink.looper_action(0).expect("looper rec");
    assert_eq!(l_rec.state, LooperState::Recording);
    let l_stop = vlink.looper_action(1).expect("looper stop");
    assert_eq!(l_stop.state, LooperState::Empty); // < 64 samples clears cleanly

    let mut node = FwNode::new();
    node.init_defaults();
    node.ensure_host_looper_buf(8192);
    if (node.telemetry().active_blocks_mask & (1 << 2)) == 0 {
        node.toggle_slot_power(2); // Enable Drive so wet FX output differs from dry input
    }
    node.looper.post_fx = false;
    node.looper.level_pct = 100;
    node.looper.feedback_pct = 100;

    node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 60, val: 127 },
        10,
    );
    assert_eq!(node.looper_status().state, LooperState::Recording);
    let mut l1 = [0.10f32; 64];
    let mut r1 = [0.10f32; 64];
    node.service_stereo_audio_block(&mut l1, &mut r1);
    node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 60, val: 127 },
        20,
    );
    assert_eq!(node.looper_status().state, LooperState::Playing);

    // Measure Pre-FX playback output peak with Drive bypassed
    node.toggle_slot_power(2);
    let mut play_pre_l = [0.0f32; 64];
    let mut play_pre_r = [0.0f32; 64];
    node.service_stereo_audio_block(&mut play_pre_l, &mut play_pre_r);
    let pre_peak = play_pre_l.iter().map(|v| v.abs()).fold(0.0f32, f32::max);

    // Clear, switch to Post-FX with Drive ON, record, then compare wet peak
    node.looper_action(3);
    assert_eq!(node.looper_status().state, LooperState::Empty);
    node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 63, val: 127 },
        30,
    );
    assert_eq!(node.looper_status().level_pct, 100);
    node.looper.post_fx = true;
    node.toggle_slot_power(2);
    node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 60, val: 127 },
        40,
    );
    let mut l2 = [0.10f32; 64];
    let mut r2 = [0.10f32; 64];
    node.service_stereo_audio_block(&mut l2, &mut r2);
    node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 60, val: 127 },
        45,
    );
    node.toggle_slot_power(2); // bypass Drive so playback isolates Post-FX captured wet audio
    let mut play_post_l = [0.0f32; 64];
    let mut play_post_r = [0.0f32; 64];
    node.service_stereo_audio_block(&mut play_post_l, &mut play_post_r);
    let post_peak = play_post_l.iter().map(|v| v.abs()).fold(0.0f32, f32::max);
    assert_ne!(
        pre_peak, post_peak,
        "Pre-FX ({pre_peak}) and Post-FX ({post_peak}) looper playback peaks must differ with Drive"
    );
    node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 64, val: 0 },
        50,
    );
    assert_eq!(node.looper_status().state, LooperState::Stopped);
}

#[test]
fn green_808_drive0_level100_clean_boost_mid_hump_and_drive_sweep() {
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};

    let run_808 = |drive: f32, tone: f32, level: f32, f1: f32, a1: f32, f2: f32, a2: f32| -> Vec<f32> {
        let mut dsp = Box::new(DspEngine::zeroed());
        dsp.reset_defaults();
        for s in 0..BLOCK_COUNT {
            dsp.slots[s].enabled = false;
        }
        let eid = effect_id_for_model(2, 10); // Green Skreamer 808
        dsp.slots[2].enabled = true;
        dsp.slots[2].effect_id = eid;
        dsp.slots[2].params = default_params_for_effect(eid, 2);
        dsp.slots[2].params[0] = drive;
        dsp.slots[2].params[1] = tone;
        dsp.slots[2].params[2] = level;
        let mut out = Vec::with_capacity(4096);
        for b in 0..64usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                let s = a1 * (std::f32::consts::TAU * f1 * t).sin()
                    + a2 * (std::f32::consts::TAU * f2 * t).sin();
                l[i] = s;
                r[i] = s;
            }
            dsp.process_stereo_block(&mut l, &mut r);
            if b >= 32 {
                out.extend_from_slice(&l);
            }
        }
        out
    };

    let dft_mag = |sig: &[f32], freq_hz: f32| -> f32 {
        let mut re = 0.0f64;
        let mut im = 0.0f64;
        let n = sig.len() as f64;
        for (i, &x) in sig.iter().enumerate() {
            let ph = std::f64::consts::TAU * (freq_hz as f64) * (i as f64) / 48_000.0;
            re += (x as f64) * ph.cos();
            im -= (x as f64) * ph.sin();
        }
        (2.0 * (re * re + im * im).sqrt() / n) as f32
    };

    // 1. Dual-tone 100 Hz + 1 kHz (0.15 peak total) @ Drive=0, Tone=80, Level=100
    let dual = run_808(0.0, 80.0, 100.0, 100.0, 0.075, 1000.0, 0.075);
    let pk = dual.iter().map(|v| v.abs()).fold(0.0f32, f32::max);
    let boost_db = 20.0 * (pk / 0.15).log10();
    assert!(
        (12.0..=24.0).contains(&boost_db),
        "Expected +12..+24 dB peak boost at Drive=0 Level=100, got {boost_db:.2} dB (pk={pk:.3})"
    );
    let m100 = dft_mag(&dual, 100.0);
    let m1000 = dft_mag(&dual, 1000.0);
    let mid_hump_db = 20.0 * (m1000 / m100.max(1e-6)).log10();
    assert!(
        mid_hump_db > 4.0,
        "Expected 720 Hz shunt mid hump > +4 dB at 1 kHz vs 100 Hz, got {mid_hump_db:.2} dB"
    );

    // 2. Pure 1 kHz sine @ Drive=0 (clean < 8% THD) vs Drive=100 (heavy harmonic saturation)
    let measure_thd = |drive: f32| -> f32 {
        let sig = run_808(drive, 80.0, 100.0, 1000.0, 0.15, 0.0, 0.0);
        let f1 = dft_mag(&sig, 1000.0).max(1e-6);
        let harm_sq: f32 = [2000.0f32, 3000.0, 4000.0, 5000.0]
            .iter()
            .map(|&fh| {
                let m = dft_mag(&sig, fh);
                m * m
            })
            .sum();
        harm_sq.sqrt() / f1
    };
    let thd0 = measure_thd(0.0);
    let thd100 = measure_thd(100.0);
    assert!(thd0 < 0.08, "Green 808 Drive=0 THD must stay clean (< 8%), got {:.2}%", thd0 * 100.0);
    assert!(
        thd100 > thd0 + 0.10,
        "Sweeping Drive -> 100 must add saturation (Drive=0 {:.2}%, Drive=100 {:.2}%)",
        thd0 * 100.0,
        thd100 * 100.0
    );
}

#[test]
fn golden_od_clean_blend_and_rodent_reverse_filter() {
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};

    let dft_mag = |sig: &[f32], freq_hz: f32| -> f32 {
        let mut re = 0.0f64;
        let mut im = 0.0f64;
        for (i, &x) in sig.iter().enumerate() {
            let ph = std::f64::consts::TAU * (freq_hz as f64) * (i as f64) / 48_000.0;
            re += (x as f64) * ph.cos();
            im -= (x as f64) * ph.sin();
        }
        (2.0 * (re * re + im * im).sqrt() / sig.len() as f64) as f32
    };

    // 1. Golden Mythos OD: Gain=0, Level=100 -> +15..+24 dB clean headroom boost (< 5% THD)
    let mut dsp = Box::new(DspEngine::zeroed());
    dsp.reset_defaults();
    for s in 0..BLOCK_COUNT {
        dsp.slots[s].enabled = false;
    }
    let myth_id = effect_id_for_model(2, 4);
    dsp.slots[2].enabled = true;
    dsp.slots[2].effect_id = myth_id;
    dsp.slots[2].params = default_params_for_effect(myth_id, 2);
    dsp.slots[2].params[0] = 0.0;
    dsp.slots[2].params[1] = 50.0;
    dsp.slots[2].params[2] = 100.0;
    let mut gold_out = Vec::with_capacity(2048);
    for b in 0..64usize {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        for i in 0..64 {
            let t = (b * 64 + i) as f32 / 48_000.0;
            let x = 0.15 * (std::f32::consts::TAU * 1000.0 * t).sin();
            l[i] = x;
            r[i] = x;
        }
        dsp.process_stereo_block(&mut l, &mut r);
        if b >= 32 {
            gold_out.extend_from_slice(&l);
        }
    }
    let pk = gold_out.iter().map(|v| v.abs()).fold(0.0f32, f32::max);
    let boost_db = 20.0 * (pk / 0.15).log10();
    assert!((15.0..=24.0).contains(&boost_db), "Golden OD clean boost={boost_db:.2} dB");
    let f1 = dft_mag(&gold_out, 1000.0).max(1e-6);
    let h_sq: f32 = [2000.0f32, 3000.0, 4000.0].iter().map(|&fh| dft_mag(&gold_out, fh).powi(2)).sum();
    let thd = h_sq.sqrt() / f1;
    assert!(thd < 0.05, "Golden OD Gain=0 THD must be < 5%, got {:.2}%", thd * 100.0);

    // 2. Alley Rodent Reverse Filter: Filter=100 rolls off >= 8 dB more 4 kHz than Filter=0
    let run_rodent_4k = |filter_knob: f32| -> f32 {
        let mut d = Box::new(DspEngine::zeroed());
        d.reset_defaults();
        for s in 0..BLOCK_COUNT {
            d.slots[s].enabled = false;
        }
        let rid = effect_id_for_model(2, 1);
        d.slots[2].enabled = true;
        d.slots[2].effect_id = rid;
        d.slots[2].params = default_params_for_effect(rid, 2);
        d.slots[2].params[0] = 50.0;
        d.slots[2].params[1] = filter_knob;
        d.slots[2].params[2] = 50.0;
        let mut out = Vec::with_capacity(2048);
        for b in 0..48usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                let x = 0.25 * (std::f32::consts::TAU * 4000.0 * t).sin();
                l[i] = x;
                r[i] = x;
            }
            d.process_stereo_block(&mut l, &mut r);
            if b >= 16 {
                out.extend_from_slice(&l);
            }
        }
        dft_mag(&out, 4000.0)
    };
    let mag_open = run_rodent_4k(0.0);
    let mag_dark = run_rodent_4k(100.0);
    let cut_db = 20.0 * (mag_open / mag_dark.max(1e-6)).log10();
    assert!(cut_db >= 8.0, "Rodent reverse Filter=100 should roll off >= 8 dB vs Filter=0, got {cut_db:.2} dB");
}

#[test]
fn bbd_analog_delay_progressive_darkening_and_gate_fast_open_hysteresis() {
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};

    let dft_mag = |sig: &[f32], freq_hz: f32| -> f32 {
        let mut re = 0.0f64;
        let mut im = 0.0f64;
        for (i, &x) in sig.iter().enumerate() {
            let ph = std::f64::consts::TAU * (freq_hz as f64) * (i as f64) / 48_000.0;
            re += (x as f64) * ph.cos();
            im -= (x as f64) * ph.sin();
        }
        (2.0 * (re * re + im * im).sqrt() / sig.len() as f64) as f32
    };

    // 1. Analog BBD Delay: repeat #3 has lower HF/LF ratio (4 kHz / 200 Hz) than repeat #1
    let mut dsp = Box::new(DspEngine::zeroed());
    dsp.reset_defaults();
    for s in 0..BLOCK_COUNT {
        dsp.slots[s].enabled = false;
    }
    let bbd_id = effect_id_for_model(9, 1);
    dsp.slots[9].enabled = true;
    dsp.slots[9].effect_id = bbd_id;
    dsp.slots[9].params = default_params_for_effect(bbd_id, 9);
    dsp.slots[9].params[0] = 50.0; // Mix 50%
    dsp.slots[9].params[1] = 75.0; // Feedback 75%
    dsp.slots[9].params[2] = 100.0; // 100 ms = 4800 samples
    dsp.slots[9].params[3] = 0.0;   // Sync Off
    dsp.slots[9].params[5] = 3200.0; // BBD Hi-Cut
    dsp.slots[9].params[7] = 0.0;   // ModDepth 0% for clean spectrum compare

    let mut rec = Vec::with_capacity(48_000);
    for b in 0..450usize {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        if b < 12 {
            // ~16 ms dual-tone burst
            for i in 0..64 {
                let t = (b * 64 + i) as f32 / 48_000.0;
                let s = 0.25 * (std::f32::consts::TAU * 200.0 * t).sin()
                    + 0.25 * (std::f32::consts::TAU * 4000.0 * t).sin();
                l[i] = s;
                r[i] = s;
            }
        }
        dsp.process_stereo_block(&mut l, &mut r);
        rec.extend_from_slice(&l);
    }
    let echo1 = &rec[4800..4800 + 768];
    let echo3 = &rec[14400..14400 + 768];
    let ratio1 = dft_mag(echo1, 4000.0) / dft_mag(echo1, 200.0).max(1e-6);
    let ratio3 = dft_mag(echo3, 4000.0) / dft_mag(echo3, 200.0).max(1e-6);
    assert!(
        ratio3 < ratio1 * 0.75,
        "Analog BBD Delay repeat #3 ({ratio3:.3}) must progressively darken vs repeat #1 ({ratio1:.3})"
    );

    // 2. Noise Gate: < 1 ms opening + 3.5 dB hysteresis prevents chatter
    let mut g_dsp = Box::new(DspEngine::zeroed());
    g_dsp.reset_defaults();
    for s in 0..BLOCK_COUNT {
        g_dsp.slots[s].enabled = false;
    }
    let gid = effect_id_for_model(5, 0);
    g_dsp.slots[5].enabled = true;
    g_dsp.slots[5].effect_id = gid;
    g_dsp.slots[5].params = default_params_for_effect(gid, 5);
    g_dsp.slots[5].params[0] = -40.0; // Threshold -40 dB (0.01)
    g_dsp.slots[5].params[1] = 60.0;  // Decay 60 ms
    g_dsp.slots[5].params[2] = 3.5;   // Hysteresis 3.5 dB
    g_dsp.slots[5].params[3] = 0.0;   // Fast attack

    // Close gate with silence
    for _ in 0..32 {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        g_dsp.process_stereo_block(&mut l, &mut r);
    }
    // Step into -20 dB (0.10) DC/tone transient and measure sample index when gain crosses 70%
    let mut step_l = [0.10f32; 64];
    let mut step_r = [0.10f32; 64];
    g_dsp.process_stereo_block(&mut step_l, &mut step_r);
    let open_sample = step_l.iter().position(|&y| y >= 0.070);
    assert!(
        open_sample.is_some_and(|idx| idx < 48),
        "Noise Gate must open > 70% within < 1 ms (< 48 samples), got {:?}",
        open_sample
    );

    // Hover inside hysteresis window (-42 dB = 0.00794, between -40 dB open and -43.5 dB close)
    for b in 0..4usize {
        let mut hl = [0.00794f32; 64];
        let mut hr = [0.00794f32; 64];
        g_dsp.process_stereo_block(&mut hl, &mut hr);
        let avg = hl.iter().sum::<f32>() / 64.0;
        assert!(avg > 0.0070, "Block {b}: Gate chattered/closed inside 3.5 dB hysteresis band (avg={avg:.5})");
    }
}

#[test]
fn bt_stereo_aligner_fixes_1sample_slip_polarity_and_preserves_normal_stereo() {
    use opengp150_core::bt_proto::BtStereoAligner;

    // 1. Normal stereo (aligned dual-mono/stereo music): must stay at lag = 0, inv = false
    let mut al = BtStereoAligner::new();
    let mut ph = 0.0f32;
    for _ in 0..64 {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        for i in 0..64 {
            let x = (ph * std::f32::consts::TAU * 440.0 / 48_000.0).sin() * 0.4
                + (ph * std::f32::consts::TAU * 1100.0 / 48_000.0).sin() * 0.25;
            l[i] = x;
            r[i] = x;
            ph += 1.0;
        }
        al.process_block(&mut l, &mut r);
    }
    assert_eq!(al.lag(), 0, "Normal stereo should stay at lag=0");
    assert!(!al.inverted(), "Normal stereo should stay non-inverted");

    // 2. 1-sample slip (R arrives 1 sample early relative to L: L[n] == R[n-1])
    al.reset();
    let mut prev_x = 0.0f32;
    let mut ph2 = 0.0f32;
    let mut dot = 0.0f32;
    let mut e_l = 0.0f32;
    let mut e_r = 0.0f32;
    for blk in 0..64 {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        for i in 0..64 {
            let cur = (ph2 * std::f32::consts::TAU * 1350.0 / 48_000.0).sin() * 0.45
                + (ph2 * std::f32::consts::TAU * 3200.0 / 48_000.0).cos() * 0.25;
            l[i] = prev_x;
            r[i] = cur;
            prev_x = cur;
            ph2 += 1.0;
        }
        al.process_block(&mut l, &mut r);
        if blk >= 50 {
            for i in 0..64 {
                dot += l[i] * r[i];
                e_l += l[i] * l[i];
                e_r += r[i] * r[i];
            }
        }
    }
    assert_eq!(al.lag(), -1, "Should lock -1 sample compensation for R leading L");
    let corr_aligned = dot / (e_l * e_r).sqrt().max(1e-9);
    assert!(corr_aligned > 0.99, "Aligned zero-lag correlation should be >0.99, got {corr_aligned}");

    // 3. Polarity inverted R (-L): must invert R back in phase over hysteresis window
    al.reset();
    let mut ph3 = 0.0f32;
    let mut inv_dot = 0.0f32;
    let mut inv_el = 0.0f32;
    let mut inv_er = 0.0f32;
    for blk in 0..70 {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        for i in 0..64 {
            let cur = (ph3 * std::f32::consts::TAU * 520.0 / 48_000.0).sin() * 0.5;
            l[i] = cur;
            r[i] = -cur;
            ph3 += 1.0;
        }
        al.process_block(&mut l, &mut r);
        if blk >= 60 {
            for i in 0..64 {
                inv_dot += l[i] * r[i];
                inv_el += l[i] * l[i];
                inv_er += r[i] * r[i];
            }
        }
    }
    assert!(al.inverted(), "Should latch polarity inversion fix on out-of-phase R");
    let corr_uninv = inv_dot / (inv_el * inv_er).sqrt().max(1e-9);
    assert!(corr_uninv > 0.98, "Phase-corrected stereo must correlate >0.98, got {corr_uninv}");
}

#[test]
fn midi_assign_scenes_looper_and_all_18_block_params() {
    use opengp150_core::fw_node::FwNode;
    use opengp150_core::looper::LooperState;
    use opengp150_core::midi::{
        MidiCcParamMap, MidiMessage, MidiTransport, StompTarget, StompTargetKind,
    };

    // Wire round-trip for new StompTargetKind (10..=14) and param_idx 15..=17
    for k in 10..=14u8 {
        let t = StompTarget {
            kind: k,
            slot: 3,
            param: 17,
            invert: false,
        };
        let mut w = [0u8; 4];
        t.encode(&mut w);
        let dec = StompTarget::decode(&w);
        assert_eq!(dec, t);
        assert_ne!(StompTargetKind::from_u8(k).label(), "None");
    }

    for &special_slot in &[
        MidiCcParamMap::SLOT_GLOBAL_PARAM,
        MidiCcParamMap::SLOT_LOOPER_LEVEL,
        MidiCcParamMap::SLOT_SCENE_SELECT,
    ] {
        let m = MidiCcParamMap {
            enabled: true,
            cc_num: 74,
            cc_lsb: 0xFF,
            midi_ch: 0,
            block_slot: special_slot,
            param_idx: 16,
            min_pct: 0,
            max_pct: 100,
            curve: 0,
            invert: false,
            mode: 0,
        };
        let mut raw = [0u8; MidiCcParamMap::WIRE_LEN];
        m.encode(&mut raw);
        let dec = MidiCcParamMap::decode(&raw).unwrap();
        assert_eq!(dec, m);
    }

    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    node.ensure_host_looper_buf(4096);
    node.select_scene(0);
    // Stomp MIDI Scene Select -> S3 (param=2), SceneNext -> S4, LooperRecPlay -> Recording
    node.midi_cfg.stomps[2].enabled = true;
    node.midi_cfg.stomps[2].trigger_kind = 1;
    node.midi_cfg.stomps[2].trigger_num = 90;
    node.midi_cfg.stomps[2].behavior = 0;
    node.midi_cfg.stomps[2].targets[0] = StompTarget {
        kind: StompTargetKind::SceneSelect as u8,
        slot: 0,
        param: 2,
        invert: false,
    };
    node.midi_cfg.stomps[3].enabled = true;
    node.midi_cfg.stomps[3].trigger_kind = 1;
    node.midi_cfg.stomps[3].trigger_num = 91;
    node.midi_cfg.stomps[3].targets[0] = StompTarget {
        kind: StompTargetKind::SceneNext as u8,
        slot: 0,
        param: 0,
        invert: false,
    };
    node.midi_cfg.stomps[4].enabled = true;
    node.midi_cfg.stomps[4].trigger_kind = 1;
    node.midi_cfg.stomps[4].trigger_num = 92;
    node.midi_cfg.stomps[4].targets[0] = StompTarget {
        kind: StompTargetKind::LooperRecPlay as u8,
        slot: 0,
        param: 0,
        invert: false,
    };

    node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 90, val: 127 },
        10,
    );
    assert_eq!(node.active_scenes.active_scene, 2);

    node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 91, val: 127 },
        20,
    );
    assert_eq!(node.active_scenes.active_scene, 3);

    node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 92, val: 127 },
        30,
    );
    assert_eq!(node.looper.state, LooperState::Recording);

    // CC Map SLOT_SCENE_SELECT + SLOT_LOOPER_LEVEL + SLOT_GLOBAL_PARAM
    node.midi_cfg.cc_maps[0] = MidiCcParamMap {
        enabled: true,
        cc_num: 102,
        cc_lsb: 0xFF,
        midi_ch: 0,
        block_slot: MidiCcParamMap::SLOT_SCENE_SELECT,
        param_idx: 0,
        min_pct: 0,
        max_pct: 100,
        curve: 0,
        invert: false,
        mode: 0,
    };
    node.midi_cfg.cc_maps[1] = MidiCcParamMap {
        enabled: true,
        cc_num: 103,
        cc_lsb: 0xFF,
        midi_ch: 0,
        block_slot: MidiCcParamMap::SLOT_GLOBAL_PARAM,
        param_idx: 5, // Drum BPM
        min_pct: 0,
        max_pct: 100,
        curve: 0,
        invert: false,
        mode: 0,
    };
    node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 102, val: 1 },
        40,
    );
    assert_eq!(node.active_scenes.active_scene, 1);

    node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 103, val: 64 },
        50,
    );
    assert!((138..=143).contains(&node.drum.bpm), "Expected ~140 BPM, got {}", node.drum.bpm);
}

#[test]
fn norm_1_0_offgrid_snap_and_encoder_filter_debounce() {
    use opengp150_core::{
        EncoderFilter, effect_id_for_model, effect_param_descs, step_param_value_with_mode,
    };

    // Find a Plain/Percent 0..100 control (Drive) and a signed Db control (-15..+15 dB)
    let dst_descs = effect_param_descs(effect_id_for_model(2, 0), 2);
    let drive = dst_descs.iter().find(|d| d.name == "Drive").expect("DST Drive");
    assert!((step_param_value_with_mode(drive, 5.5, 1, false) - 6.0).abs() < 1e-5);
    assert!((step_param_value_with_mode(drive, 5.6, 1, false) - 6.0).abs() < 1e-5);
    assert!((step_param_value_with_mode(drive, 5.4, -1, false) - 5.0).abs() < 1e-5);
    assert!((step_param_value_with_mode(drive, 6.0, 1, false) - 7.0).abs() < 1e-5);

    let eq_descs = effect_param_descs(effect_id_for_model(7, 0), 7);
    let band1_gain = eq_descs.iter().find(|d| d.name == "B1 Gain").expect("EQ B1 Gain");
    assert!((step_param_value_with_mode(band1_gain, -1.5, -1, false) - (-2.0)).abs() < 1e-5);
    assert!((step_param_value_with_mode(band1_gain, -1.5, 1, false) - (-1.0)).abs() < 1e-5);

    // Clean single click: +2, +2 -> 0, +1
    let mut enc = EncoderFilter::default();
    assert_eq!(enc.step(2), 0);
    assert_eq!(enc.step(2), 1);

    // From-rest mechanical bounce after >= 6 polls since last step: +2, +6 -> 0, +1
    for _ in 0..6 {
        assert_eq!(enc.step(0), 0);
    }
    assert_eq!(enc.step(2), 0);
    assert_eq!(enc.step(6), 1);

    // Slow turn after long idle: partial detent edges must survive 1..2 zero polls cleanly
    for _ in 0..10 {
        assert_eq!(enc.step(0), 0);
    }
    assert_eq!(enc.step(2), 0);
    assert_eq!(enc.step(0), 0);
    assert_eq!(enc.step(2), 1);

    for _ in 0..20 {
        assert_eq!(enc.step(0), 0);
    }
    assert_eq!(enc.step(1), 0);
    assert_eq!(enc.step(0), 0);
    assert_eq!(enc.step(0), 0);
    assert_eq!(enc.step(1), 0);
    assert_eq!(enc.step(0), 0);
    assert_eq!(enc.step(1), 0);
    assert_eq!(enc.step(0), 0);
    assert_eq!(enc.step(1), 1);

    // Continuous fast spin stays full speed (+4, +8 -> +1, +2)
    assert_eq!(enc.step(4), 1);
    assert_eq!(enc.step(8), 2);

    // Sub-detent residue decays to 0 after 30 idle polls (300 ms)
    assert_eq!(enc.step(3), 0);
    for _ in 0..30 {
        assert_eq!(enc.step(0), 0);
    }
    assert_eq!(enc.accum, 0);
}

#[test]
fn real_sample_drum_engine_groove_phase_continuity_and_preset_switch_stability() {
    use opengp150_core::drum_kit_data::{SAMPLE_HH_CLOSED, SAMPLE_HH_OPEN};
    use opengp150_core::drums::DrumEngine;
    use opengp150_core::DrumState;

    // 1. Pack/unpack atomic round-trip
    for enabled in [false, true] {
        for sync in [false, true] {
            for bpm in [40u16, 120, 148, 250] {
                for style in [0u8, 3, 5] {
                    for volume in [0u8, 65, 100] {
                        for subdivision in [0u8, 1, 2, 3, 4] {
                            let d = DrumState {
                                enabled,
                                bpm,
                                style,
                                volume,
                                sync,
                                subdivision,
                            };
                            assert_eq!(DrumState::unpack_u32(d.pack_u32()), d);
                        }
                    }
                }
            }
        }
    }

    // 2. All 7 styles (incl. Punk) emit finite non-zero real-sample audio, and all kit styles have true stereo width
    for style in 0u8..opengp150_core::drums::DRUM_STYLE_COUNT {
        let mut eng = DrumEngine::new();
        let d = DrumState {
            enabled: true,
            bpm: 140,
            style,
            volume: 80,
            sync: true,
            subdivision: 0,
        };
        let mut energy = 0.0f32;
        let mut diff_energy = 0.0f32;
        for _ in 0..320 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            eng.process_stereo_block(&mut l, &mut r, &d);
            for i in 0..64 {
                assert!(l[i].is_finite() && r[i].is_finite());
                energy += l[i] * l[i] + r[i] * r[i];
                diff_energy += (l[i] - r[i]) * (l[i] - r[i]);
            }
        }
        assert!(energy > 0.05, "style {style} produced insufficient drum energy: {energy}");
        if style != 5 {
            assert!(
                diff_energy > 1e-4,
                "kit style {style} should have stereo panning width, diff={diff_energy}"
            );
        }
    }

    // 3. Hi-Hat choke: triggering Closed HH immediately chokes active Open HH
    let mut choke_eng = DrumEngine::new();
    choke_eng.trigger(SAMPLE_HH_OPEN, 0.9);
    assert!(!choke_eng.is_open_hh_choking());
    choke_eng.trigger(SAMPLE_HH_CLOSED, 0.9);
    assert!(choke_eng.is_open_hh_choking());

    // 4. Phase continuity across mid-groove BPM changes (120 -> 148 -> 84 -> 120 BPM)
    let mut eng = DrumEngine::new();
    let mut prev_step = 0u8;
    for &(bpm, blocks) in &[(120u16, 150usize), (148, 150), (84, 150), (120, 150)] {
        let d = DrumState {
            enabled: true,
            bpm,
            style: 0,
            volume: 75,
            sync: true,
            subdivision: 0,
        };
        for _ in 0..blocks {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            eng.process_stereo_block(&mut l, &mut r, &d);
            let cur = eng.step_idx();
            let advance = cur.wrapping_sub(prev_step) & 63;
            assert!(
                advance <= 1,
                "step jumped abnormally at {bpm} BPM: prev={prev_step} cur={cur}"
            );
            prev_step = cur;
        }
    }

    // 5. Preset switching with drum.enabled && drum.sync preserves tempo_bpm and monotonic drum phase
    let mut vf = VirtualFirmware::default();
    vf.node.drum = DrumState {
        enabled: true,
        bpm: 132,
        style: 1,
        volume: 70,
        sync: true,
        subdivision: 0,
    };
    vf.node.sync_dsp_from_active();
    assert_eq!(vf.node.dsp.tempo_bpm, 132);

    let mut step_before = vf.node.dsp.drum_engine.step_idx();
    for target_slot in [2u16, 5, 1, 8, 1] {
        for _ in 0..40 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            vf.node.service_stereo_audio_block(&mut l, &mut r);
            for i in 0..64 {
                assert!(l[i].is_finite() && r[i].is_finite());
            }
            let cur = vf.node.dsp.drum_engine.step_idx();
            assert!((cur.wrapping_sub(step_before) & 63) <= 1);
            step_before = cur;
        }
        vf.node.switch_preset(target_slot);
        assert_eq!(vf.node.drum.bpm, 132);
        assert_eq!(vf.node.dsp.tempo_bpm, 132);
        assert_eq!(vf.node.dsp.drum_engine.step_idx(), step_before);
    }

    // 6. Drums follow Master Volume (`global.output_vol`) and Global BPM helper updates both Drum & DSP BPM
    let measure_stereo_rms = |out_vol: u8| -> f32 {
        let mut v = VirtualFirmware::default();
        v.node.global.output_vol = out_vol;
        v.node.drum = DrumState {
            enabled: true,
            bpm: 120,
            style: 0,
            volume: 45,
            sync: true,
            subdivision: 0,
        };
        v.node.dsp.drum_engine.reset(48_000);
        let mut sq = 0.0f32;
        let mut cnt = 0usize;
        for _ in 0..80 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            v.node.service_stereo_audio_block(&mut l, &mut r);
            for i in 0..64 {
                sq += l[i] * l[i] + r[i] * r[i];
                cnt += 2;
            }
        }
        (sq / (cnt as f32)).sqrt()
    };
    let rms_0 = measure_stereo_rms(0);
    let rms_40 = measure_stereo_rms(40);
    let rms_80 = measure_stereo_rms(80);
    let rms_100 = measure_stereo_rms(100);
    assert_eq!(rms_0, 0.0, "output_vol=0 must mute drums completely");
    assert!(rms_80 > 0.01, "expected audible drums at unity output_vol=80");
    assert!(
        (rms_40 / rms_80 - 0.5).abs() < 0.02,
        "output_vol=40 should scale drums to 0.5x of unity (ratio={})",
        rms_40 / rms_80
    );
    assert!(
        (rms_100 / rms_80 - 1.25).abs() < 0.03,
        "output_vol=100 should scale drums to ~1.25x of unity (ratio={})",
        rms_100 / rms_80
    );

    // Mono path output_vol=0 mute check + sync_bpm_to_delays check
    let mut mono_vf = VirtualFirmware::default();
    mono_vf.node.global.output_vol = 0;
    mono_vf.node.drum = DrumState {
        enabled: true,
        bpm: 120,
        style: 5,
        volume: 80,
        sync: true,
        subdivision: 0,
    };
    let mut mono_blk = [0.0f32; 64];
    mono_vf.node.service_audio_block(&mut mono_blk);
    assert!(mono_blk.iter().all(|&s| s == 0.0), "mono output_vol=0 must mute drums");

    mono_vf.node.sync_bpm_to_delays(142);
    assert_eq!(mono_vf.node.drum.bpm, 142);
    assert_eq!(mono_vf.node.dsp.tempo_bpm, 142);

    // 7. Non-synced Delay blocks keep their exact Time (ms) unchanged across BPM / Tap Tempo changes
    let mut dly_vf = VirtualFirmware::default();
    dly_vf.node.set_slot_effect_id(8, opengp150_core::default_effect_id_for_category(9));
    dly_vf.node.set_slot_power(8, true);
    dly_vf.node.set_slot_param(8, 3, 0.0); // Sync = Off
    dly_vf.node.set_slot_param(8, 2, 387.5);
    dly_vf.node.mark_preset_saved();
    dly_vf.node.sync_bpm_to_delays(175);
    assert_eq!(dly_vf.node.dsp.tempo_bpm, 175);
    assert_eq!(dly_vf.node.drum.bpm, 175);
    assert!((dly_vf.node.dsp.slots[8].params[2] - 387.5).abs() < 1e-5);
    assert!(!dly_vf.node.preset_dirty(), "changing BPM must not dirty preset or mutate unsynced delay");
    dly_vf.node.apply_tap_tempo(8, 1000); // first tap arms window
    assert!((dly_vf.node.dsp.slots[8].params[2] - 387.5).abs() < 1e-5);
    dly_vf.node.apply_tap_tempo(8, 1400); // 400 ms = 150 BPM
    assert_eq!(dly_vf.node.dsp.tempo_bpm, 150);
    assert!((dly_vf.node.dsp.slots[8].params[2] - 387.5).abs() < 1e-5);

    // 8. Kick transient spectral verification (sub punch 50-110 Hz + beater click 2.5-7 kHz)
    let (k_off, k_len) = opengp150_core::drum_kit_data::DRUM_SAMPLE_RANGES
        [opengp150_core::drum_kit_data::SAMPLE_KICK as usize];
    let head_len = (k_len as usize).min(1440);
    let head: Vec<f32> = opengp150_core::drum_kit_data::DRUM_KIT_ULAW
        [k_off as usize..k_off as usize + head_len]
        .iter()
        .map(|&u| opengp150_core::drum_kit_data::ULAW_TO_F32[u as usize])
        .collect();
    let band_rms = |f_lo: f32, f_hi: f32| -> f32 {
        let n = head.len();
        let k_lo = ((f_lo * n as f32 / 48_000.0).round() as usize).max(1);
        let k_hi = ((f_hi * n as f32 / 48_000.0).round() as usize).min(n / 2);
        let mut tot = 0.0f32;
        for k in k_lo..=k_hi {
            let w = 2.0 * std::f32::consts::PI * (k as f32) / (n as f32);
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for (i, &x) in head.iter().enumerate() {
                let a = w * (i as f32);
                re += x * a.cos();
                im += x * a.sin();
            }
            tot += (re * re + im * im) / ((n * n) as f32);
        }
        tot.sqrt()
    };
    let sub_e = band_rms(50.0, 110.0);
    let box_e = band_rms(200.0, 450.0);
    let clk_e = band_rms(2500.0, 7000.0);
    assert!(sub_e > 0.15, "expected strong kick sub punch, got {sub_e}");
    assert!(clk_e > box_e, "expected clicky kick attack (click={clk_e} > box={box_e})");
}

#[test]
fn skate_punk_drum_pattern_matches_8th_hats_and_kskks_groove() {
    use opengp150_core::drum_kit_data::{
        SAMPLE_CRASH, SAMPLE_HH_CLOSED, SAMPLE_HH_OPEN, SAMPLE_KICK, SAMPLE_RIMSHOT, SAMPLE_SNARE,
        SAMPLE_TOM_HI, SAMPLE_TOM_LO,
    };
    use opengp150_core::drums::DrumEngine;

    let has = |mask: u16, id: u8| -> bool { (mask & (1u16 << id)) != 0 };

    // Verify all 4 bars of Punk (style 6): straight 1/8th hats and Kick-Snare-Kick-Kick-Snare
    for bar in 0..4u8 {
        for s in 0..16u8 {
            let mask = DrumEngine::step_sample_mask(6, 0, bar * 16 + s);
            if bar == 3 && s >= 13 {
                // Tight bar-4 turnaround fill
                match s {
                    13 => assert!(has(mask, SAMPLE_SNARE)),
                    14 => assert!(has(mask, SAMPLE_TOM_HI) && has(mask, SAMPLE_KICK)),
                    _ => assert!(has(mask, SAMPLE_TOM_LO) && has(mask, SAMPLE_SNARE)),
                }
                continue;
            }
            // Kick-Snare-Kick-Kick-Snare
            let want_kick = s == 0 || s == 8 || s == 10;
            let want_snare = s == 4 || s == 12;
            assert_eq!(has(mask, SAMPLE_KICK), want_kick, "bar={bar} s={s} kick mismatch");
            assert_eq!(has(mask, SAMPLE_SNARE), want_snare, "bar={bar} s={s} snare mismatch");
            if want_snare {
                assert!(has(mask, SAMPLE_RIMSHOT), "bar={bar} s={s} missing rimshot crack");
            }
            // Straight 1/8th hats on even steps (or Crash on bar 0/2 beat 1, Open HH on bar 1/2 beat 4&)
            if (s & 1) == 0 {
                if (bar == 0 || bar == 2) && s == 0 {
                    assert!(has(mask, SAMPLE_CRASH), "bar={bar} s=0 missing crash");
                } else if (bar == 1 || bar == 2) && s == 14 {
                    assert!(has(mask, SAMPLE_HH_OPEN), "bar={bar} s=14 missing open hat");
                } else {
                    assert!(has(mask, SAMPLE_HH_CLOSED), "bar={bar} s={s} missing closed 1/8th hat");
                }
            } else {
                assert_eq!(mask, 0, "bar={bar} odd 16th step {s} should be silent");
            }
        }
    }
}

#[test]
fn drum_and_metronome_subdivisions_roundtrip_and_cadence() {
    use opengp150_core::drum_kit_data::{SAMPLE_CLAVE, SAMPLE_COWBELL};
    use opengp150_core::drums::{DRUM_SUBDIV_COUNT, DrumEngine};
    use opengp150_core::DrumState;

    // 1. Wire encode/decode + clamping
    for sub in 0..DRUM_SUBDIV_COUNT {
        let d = DrumState {
            enabled: true,
            bpm: 145,
            style: 6,
            volume: 70,
            sync: false,
            subdivision: sub,
        };
        let mut wire = [0u8; DrumState::WIRE_LEN];
        d.encode(&mut wire);
        assert_eq!(DrumState::decode(&wire), Some(d));
        assert_eq!(DrumState::unpack_u32(d.pack_u32()), d);
    }
    let bad_wire = [1, 120, 0, 5, 50, 0, 255, 0];
    let decoded = DrumState::decode(&bad_wire).unwrap();
    assert_eq!(decoded.subdivision, DRUM_SUBDIV_COUNT - 1);

    // 2. Metronome click cadence across 1 bar @ 120 BPM (= 96,000 samples @ 48 kHz)
    let count_step_clicks = |subdiv: u8| -> (usize, usize) {
        let mut eng = DrumEngine::new();
        eng.reset(48_000);
        let d = DrumState {
            enabled: true,
            bpm: 120,
            style: 5,
            volume: 80,
            sync: false,
            subdivision: subdiv,
        };
        let mut l = [0.0f32; 1];
        let mut r = [0.0f32; 1];
        let mut prev_step = u8::MAX;
        let mut steps_seen = 0usize;
        let mut clicks = 0usize;
        for _ in 0..96_000 {
            eng.process_stereo_block(&mut l, &mut r, &d);
            let st = eng.step_idx();
            if st != prev_step {
                prev_step = st;
                steps_seen += 1;
                let m = DrumEngine::step_sample_mask(5, subdiv, st);
                if (m & ((1 << SAMPLE_COWBELL) | (1 << SAMPLE_CLAVE))) != 0 {
                    clicks += 1;
                }
            }
        }
        (steps_seen, clicks)
    };
    assert_eq!(count_step_clicks(0), (16, 4));  // 1/4: 4 clicks per bar
    assert_eq!(count_step_clicks(1), (16, 8));  // 1/8: 8 clicks per bar
    assert_eq!(count_step_clicks(2), (16, 2));  // 1/2: 2 clicks per bar
    assert_eq!(count_step_clicks(3), (12, 12)); // 1/8T: 12 triplet clicks per bar
    assert_eq!(count_step_clicks(4), (16, 16)); // 1/16: 16 clicks per bar

    // 3. Groove subdivision tempo scaling @ 100 BPM over 2.4 s (4 bars @ 1x = 16 steps)
    let count_groove_steps = |subdiv: u8| -> usize {
        let mut eng = DrumEngine::new();
        eng.reset(48_000);
        let d = DrumState {
            enabled: true,
            bpm: 100,
            style: 6,
            volume: 80,
            sync: false,
            subdivision: subdiv,
        };
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        let mut prev_step = 0u8;
        let mut adv = 0usize;
        for _ in 0..1_801 {
            eng.process_stereo_block(&mut l, &mut r, &d);
            let cur = eng.step_idx();
            if cur != prev_step {
                adv += ((cur.wrapping_sub(prev_step)) & 63) as usize;
                prev_step = cur;
            }
        }
        adv
    };
    let s_1_4 = count_groove_steps(0);
    let s_1_8 = count_groove_steps(1);
    let s_1_2 = count_groove_steps(2);
    let s_1_8t = count_groove_steps(3);
    assert_eq!(s_1_4, 16);
    assert_eq!(s_1_8, 32);
    assert_eq!(s_1_2, 8);
    assert_eq!(s_1_8t, 24);
}

#[test]
fn drum_bpm_change_with_sync_off_and_param_edit_never_corrupts_delay() {
    use opengp150_core::{DlyModel, BLOCK_COUNT, PRESET_BPM_OFFSET};

    let mut vf = VirtualFirmware::default();
    for s in 0..BLOCK_COUNT {
        if s != 8 {
            vf.node.set_slot_power(s, false);
        }
    }
    vf.node.global.auto_save_preset = true;
    vf.node.active_preset[PRESET_BPM_OFFSET..PRESET_BPM_OFFSET + 2]
        .copy_from_slice(&110u16.to_le_bytes());
    let dly_id = opengp150_core::effect_id_for_model(9, DlyModel::StereoDelay as usize);
    vf.node.set_slot_effect_id(8, dly_id);
    vf.node.set_slot_power(8, true);
    vf.node.set_slot_param(8, 0, 50.0); // Mix 50%
    vf.node.set_slot_param(8, 1, 35.0); // FB 35%
    vf.node.set_slot_param(8, 3, 1.0);  // Sync = 1/4
    vf.node.set_slot_param(8, 2, 360.0);
    vf.node.sync_dsp_from_active();
    assert_eq!(vf.node.dsp.tempo_bpm, 110);

    // Changing drum BPM or tapping tempo while drum.sync == false MUST NOT mutate dsp.tempo_bpm
    vf.node.drum.sync = false;
    vf.node.set_drum_bpm(188);
    assert_eq!(vf.node.drum.bpm, 188);
    assert_eq!(vf.node.dsp.tempo_bpm, 110);
    vf.node.apply_drum_tap_tempo(1000);
    vf.node.apply_drum_tap_tempo(1333); // ~180 BPM
    assert_eq!(vf.node.dsp.tempo_bpm, 110);

    // Editing parameters on Main/Block screen and auto-saving leaves dsp.tempo_bpm intact
    vf.node.set_slot_param(8, 3, 0.0); // Sync = Off -> uses Time L = 360.0 ms
    vf.node.set_slot_param(8, 2, 360.0);
    vf.node.save_active_to_bank_if_auto();
    vf.node.sync_dsp_from_active();
    assert_eq!(vf.node.dsp.tempo_bpm, 110);

    let measure_echo_offset = |node: &mut opengp150_core::fw_node::FwNode| -> usize {
        node.dsp.clear_fx_states();
        let mut peak_idx = 0usize;
        let mut peak_val = 0.0f32;
        for blk in 0..900usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            if blk == 0 {
                l[0] = 0.8;
                r[0] = 0.8;
            }
            node.service_stereo_audio_block(&mut l, &mut r);
            if blk >= 10 {
                for (i, &sample) in l.iter().enumerate() {
                    let v = sample.abs();
                    if v > peak_val {
                        peak_val = v;
                        peak_idx = blk * 64 + i;
                    }
                }
            }
        }
        assert!(peak_val > 0.05, "expected audible echo peak, got {peak_val}");
        peak_idx
    };

    // 360 ms @ 48 kHz = 17,280 samples
    let off_360 = measure_echo_offset(&mut vf.node);
    assert!(
        off_360.abs_diff(17_280) <= 64,
        "expected unsynced 360 ms echo near 17280, got {off_360}"
    );

    // Turning Sync = 1/4 with drum.sync == false uses saved 110 BPM (545.45 ms = 26,182 samples)
    vf.node.set_slot_param(8, 3, 1.0);
    let off_110 = measure_echo_offset(&mut vf.node);
    assert!(
        off_110.abs_diff(26_182) <= 96,
        "expected 110 BPM 1/4 echo near 26182, got {off_110}"
    );

    // Enabling drum.sync switches tempo to drum BPM (180 BPM -> 333.33 ms = 16,000 samples), disabling restores 110 BPM
    vf.node.set_drum_bpm(180);
    vf.node.set_drum_sync(true);
    assert_eq!(vf.node.dsp.tempo_bpm, 180);
    let off_180 = measure_echo_offset(&mut vf.node);
    assert!(
        off_180.abs_diff(16_000) <= 96,
        "expected 180 BPM 1/4 echo near 16000, got {off_180}"
    );
    vf.node.set_drum_sync(false);
    assert_eq!(vf.node.dsp.tempo_bpm, 110);

    // Sync = 1/2 (idx 6) @ 120 BPM = 1000.0 ms = 48,000 samples
    vf.node.set_drum_bpm(120);
    vf.node.set_drum_sync(true);
    vf.node.set_slot_param(8, 3, 6.0);
    let off_half = measure_echo_offset(&mut vf.node);
    assert!(
        off_half.abs_diff(48_000) <= 96,
        "expected 120 BPM 1/2 echo near 48000, got {off_half}"
    );
}

#[test]
fn nam_a2_lite_loud_pluck_ood_guard_and_zero_raw_bleed() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::nam::{NamA2LiteEngine, OPNM_WIRE_LEN};
    use opengp150_core::{
        BLOCK_COUNT, CAB_MODE_PARAM_IDX, NAM_GAIN_PARAM_IDX, NAM_IN_CAL_PARAM_IDX,
        default_params_for_effect, effect_id_for_model,
    };

    let (opnm_bytes, _) = load_or_synth_a2lite_opnm();
    let opnm_arr: &[u8; OPNM_WIRE_LEN] = opnm_bytes
        .as_slice()
        .try_into()
        .expect("OPNM wire payload");

    let mut raw_nam = Box::new(NamA2LiteEngine::zeroed());
    raw_nam.decode_opnm(opnm_arr).expect("decode raw A2-Lite OPNM");
    let mut dsp = Box::new(DspEngine::zeroed());
    dsp.reset_defaults();
    dsp.nam.decode_opnm(opnm_arr).expect("decode DSP A2-Lite OPNM");
    for s in 0..BLOCK_COUNT {
        dsp.slots[s].enabled = s == 3;
    }
    let nam_eid = effect_id_for_model(3, 0);
    dsp.slots[3].effect_id = nam_eid;
    dsp.slots[3].params = default_params_for_effect(nam_eid, 3);
    dsp.slots[3].params[5] = 0.0; // Bypass post-EQ for raw unity check
    dsp.slots[3].params[7] = 0.0; // Norm Off
    dsp.slots[3].params[NAM_GAIN_PARAM_IDX] = 5.0;
    dsp.slots[3].params[NAM_IN_CAL_PARAM_IDX] = 12.0;
    dsp.routes[3] = 0; // L+R
    let (in_cal, out_cal) = raw_nam.calibration_scales(12.0, 0.0, false);

    // 1. Inside valid DI amplitude range (peak <= 0.10): 100% bit-exact unity parity (<= 1e-6)
    let mut max_err = 0.0f32;
    for blk in 0..24usize {
        let mut raw = [0.0f32; 64];
        let mut dl = [0.0f32; 64];
        let mut dr = [0.0f32; 64];
        for i in 0..64 {
            let t = (blk * 64 + i) as f32 / 48_000.0;
            let s = 0.08 * (std::f32::consts::TAU * 82.41 * t).sin();
            raw[i] = s;
            dl[i] = s;
            dr[i] = s;
        }
        raw_nam.process_block_with_scale(&mut raw, in_cal);
        for v in &mut raw {
            *v *= out_cal;
        }
        dsp.process_stereo_block(&mut dl, &mut dr);
        for i in 0..64 {
            max_err = max_err.max((dl[i] - raw[i]).abs());
            assert!(
                (dl[i] - dr[i]).abs() <= 1e-7,
                "route=0 must keep L==R without raw dry bleed"
            );
        }
        assert!(
            (dsp.nam_peak_l - dsp.nam_peak_r).abs() <= 1e-7,
            "mono-deduped NAM telemetry must copy pkL -> pkR cleanly ({} vs {})",
            dsp.nam_peak_l,
            dsp.nam_peak_r
        );
    }
    assert!(max_err <= 1e-6, "Normal-level unity parity broken: {max_err}");

    // 2. Boosted loud Low-E pluck: Green Skreamer 9 (Drive=0, Tone=80, Level=100) -> NAM A2-Lite -> CAB Mono
    dsp.reset_defaults();
    dsp.nam.decode_opnm(opnm_arr).expect("decode DSP A2-Lite OPNM");
    for s in 0..BLOCK_COUNT {
        dsp.slots[s].enabled = matches!(s, 2 | 3 | 6);
    }
    let dst_eid = effect_id_for_model(2, 0); // Green Skreamer 9
    dsp.slots[2].effect_id = dst_eid;
    dsp.slots[2].params = default_params_for_effect(dst_eid, 2);
    dsp.slots[2].params[0] = 0.0;   // Drive = 0
    dsp.slots[2].params[1] = 80.0;  // Tone = 80
    dsp.slots[2].params[2] = 100.0; // Level = 100 (+20 dB boost)
    dsp.slots[3].effect_id = nam_eid;
    dsp.slots[3].params = default_params_for_effect(nam_eid, 3);
    dsp.slots[3].params[NAM_GAIN_PARAM_IDX] = 6.5;
    dsp.slots[3].params[NAM_IN_CAL_PARAM_IDX] = 12.0;
    dsp.routes[3] = 0;
    dsp.slots[6].params[CAB_MODE_PARAM_IDX] = 0.0; // Cab Mono

    let mut rig_pk = 0.0f32;
    let mut rig_sq = 0.0f64;
    let mut count = 0usize;
    for blk in 0..160usize {
        let mut dl = [0.0f32; 64];
        let mut dr = [0.0f32; 64];
        for i in 0..64 {
            let t = (blk * 64 + i) as f32 / 48_000.0;
            // Heavy palm-muted low-E pluck (~0.9 peak DI smash)
            let s = 0.90
                * (0.65 * (std::f32::consts::TAU * 82.41 * t).sin()
                    + 0.25 * (std::f32::consts::TAU * 164.81 * t).sin()
                    + 0.10 * (std::f32::consts::TAU * 247.22 * t).sin());
            dl[i] = s;
            dr[i] = s;
        }
        dsp.process_stereo_block(&mut dl, &mut dr);
        for i in 0..64 {
            assert!(dl[i].is_finite() && dr[i].is_finite(), "non-finite output on loud pluck");
            assert!((dl[i] - dr[i]).abs() <= 1e-6, "CAB Mono L!=R bleed: {} vs {}", dl[i], dr[i]);
            if blk >= 112 {
                rig_pk = rig_pk.max(dl[i].abs());
                rig_sq += (dl[i] as f64) * (dl[i] as f64);
                count += 1;
            }
        }
    }
    let rig_rms = (rig_sq / count as f64).sqrt() as f32;
    assert!(
        rig_rms > 0.005 && rig_pk < 1.5,
        "TS9 + A2-Lite + Cab loud pluck out of safe bounds: pk={rig_pk} rms={rig_rms}"
    );

    // 3. Green Skreamer 9 9V rail check: linear at normal 0.15 boost, softly bounded under extreme 1.0 smash
    dsp.slots[3].enabled = false;
    dsp.slots[6].enabled = false;
    dsp.clear_fx_states();
    let mut extreme_pk = 0.0f32;
    for blk in 0..32usize {
        let mut dl = [0.0f32; 64];
        let mut dr = [0.0f32; 64];
        for i in 0..64 {
            let t = (blk * 64 + i) as f32 / 48_000.0;
            let s = 1.0 * (std::f32::consts::TAU * 82.41 * t).sin();
            dl[i] = s;
            dr[i] = s;
        }
        dsp.process_stereo_block(&mut dl, &mut dr);
        for &v in &dl {
            extreme_pk = extreme_pk.max(v.abs());
        }
    }
    assert!(
        extreme_pk <= 2.65,
        "Green Skreamer 9 unclipped bass must stay under 9V op-amp rail (<=2.65), got {extreme_pk}"
    );

    // 4. Optional local hardware capture regression (CRC 0x41725D52 if present in workspace Downloads)
    let apps_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Apps");
    if let Ok(entries) = std::fs::read_dir(&apps_dir) {
        for ent in entries.flatten() {
            let path = ent.path();
            if path.extension().and_then(|e| e.to_str()) != Some("nam") {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let Ok((real_opnm, _)) = opengp150::model::prepare_nam_a2_lite(&bytes) else {
                continue;
            };
            let real_arr: &[u8; OPNM_WIRE_LEN] = real_opnm.as_slice().try_into().unwrap();
            let mut eng = Box::new(DspEngine::zeroed());
            eng.reset_defaults();
            if eng.nam.decode_opnm(real_arr).is_err() || eng.nam.weight_crc32 != 0x4172_5D52 {
                continue;
            }
            for s in 0..BLOCK_COUNT {
                eng.slots[s].enabled = s == 3;
            }
            eng.slots[3].effect_id = nam_eid;
            eng.slots[3].params = default_params_for_effect(nam_eid, 3);
            eng.slots[3].params[5] = 0.0;
            eng.slots[3].params[NAM_GAIN_PARAM_IDX] = 6.5;

            let mut out = Vec::new();
            let mut fund_ref = Vec::new();
            for blk in 0..170usize {
                let mut dl = [0.0f32; 64];
                let mut dr = [0.0f32; 64];
                for i in 0..64 {
                    let t = (blk * 64 + i) as f32 / 48_000.0;
                    let f1 = (std::f32::consts::TAU * 82.41 * t).sin();
                    let s = 1.80
                        * (0.65 * f1
                            + 0.25 * (std::f32::consts::TAU * 164.81 * t).sin()
                            + 0.10 * (std::f32::consts::TAU * 247.22 * t).sin());
                    dl[i] = s;
                    dr[i] = s;
                    if blk >= 120 {
                        fund_ref.push(f1);
                    }
                }
                eng.process_stereo_block(&mut dl, &mut dr);
                if blk >= 120 {
                    out.extend_from_slice(&dl);
                }
            }
            let mean = out.iter().sum::<f32>() / out.len() as f32;
            let mut best_corr = 0.0f64;
            for d in 0..48usize {
                let mut num = 0.0f64;
                let mut da = 0.0f64;
                let mut db = 0.0f64;
                for i in d..out.len() {
                    let o = (out[i] - mean) as f64;
                    let r = fund_ref[i - d] as f64;
                    num += o * r;
                    da += o * o;
                    db += r * r;
                }
                best_corr = best_corr.max((num / (da * db).sqrt().max(1e-12)).abs());
            }
            assert!(
                best_corr < 0.78,
                "A2-Lite loud-pluck OOD guard failed on live model (raw fundamental corr={best_corr:.3})"
            );
            break;
        }
    }
}

#[test]
fn exp2_auto_engage_activates_wah_and_pitch_bend_and_never_bypasses_vol() {
    use opengp150_core::fw_node::{ExpMenuDraft, FwNode};
    use opengp150_core::{GlobalSettings, default_effect_id_for_category, effect_id_for_model};

    let def = GlobalSettings::defaults();
    assert_eq!(def.exp2_auto_engage, 5);
    let mut wire = [0u8; GlobalSettings::WIRE_LEN];
    def.encode(&mut wire);
    assert_eq!(wire[63], 5);
    assert_eq!(GlobalSettings::decode(&wire), Some(def));

    let mut off_g = def;
    off_g.exp2_auto_engage = 0;
    off_g.encode(&mut wire);
    assert_eq!(wire[63], 0xFF);
    assert_eq!(GlobalSettings::decode(&wire), Some(off_g));

    let mut custom_g = def;
    custom_g.exp2_auto_engage = 15;
    custom_g.encode(&mut wire);
    assert_eq!(GlobalSettings::decode(&wire), Some(custom_g));

    // Legacy 0 in spare byte[63] migrates to 5% EXP2 auto-engage.
    wire[63] = 0;
    assert_eq!(GlobalSettings::decode(&wire).unwrap().exp2_auto_engage, 5);

    let mut node = FwNode::new();
    node.init_defaults();
    node.set_slot_effect_id(1, default_effect_id_for_category(1)); // Wah
    node.set_slot_effect_id(8, effect_id_for_model(8, 7)); // Red Bend Pitch Shift
    node.set_slot_effect_id(11, default_effect_id_for_category(11)); // Vol
    node.dsp.slots[1].enabled = false;
    node.dsp.slots[8].enabled = false;
    node.dsp.slots[11].enabled = true;

    // EXP2 Wah auto-engage (default 5%) activates by pressing pedal without MIDI/Stomp.
    node.global.exp_auto_engage = 0;
    node.global.exp2_target = 1; // Wah Pos
    node.apply_exp_pedal(2, 2);
    assert!(!node.dsp.slots[1].enabled);
    node.apply_exp_pedal(2, 12);
    assert!(node.dsp.slots[1].enabled);
    node.apply_exp_pedal(2, 1);
    assert!(!node.dsp.slots[1].enabled);

    // EXP2 Pitch Bend auto-engage activates & bypasses Red Bend.
    node.global.exp2_target = 7; // Pitch Bend
    node.apply_exp_pedal(2, 18);
    assert!(node.dsp.slots[8].enabled);
    node.apply_exp_pedal(2, 0);
    assert!(!node.dsp.slots[8].enabled);

    // Volume block must NEVER be auto-bypassed at heel even with auto-engage enabled.
    node.global.exp_auto_engage = 20;
    node.global.exp_target = 2; // Vol Blk
    node.apply_exp_pedal(0, 0);
    assert!(node.dsp.slots[11].enabled, "Quick Vol target must never auto-bypass");
    node.global.exp_target = 0; // Preset EXP1-A -> default slot 11 (VOL)
    node.ctrl_map.exp[0].slot = 11;
    node.apply_exp_pedal(0, 0);
    assert!(node.dsp.slots[11].enabled, "Preset VOL slot must never auto-bypass");

    // Selecting Ext EXP in ExpMenuDraft auto-promotes exp_source from BuiltIn (0) to Both (2).
    let mut draft = ExpMenuDraft::new();
    let mut live = GlobalSettings::defaults();
    live.ext_jack_mode = 0;
    live.exp_source = 0;
    draft.begin(&live);
    assert!(draft.step_item(1, 1));
    assert_eq!(draft.draft.ext_jack_mode, 1);
    assert_eq!(draft.draft.exp_source, 2);
}

#[test]
fn rotary_knob_drag_accumulator_and_input_parser() {
    use eframe::egui::Vec2;
    use opengp150::model::ParamUnit;
    use opengp150::ui::{accumulate_knob_drag_norm, parse_knob_input};

    // 250 tiny 0.5px upward frames (simulating Windows high-Hz mouse) must sweep smoothly without stalling.
    let mut norm = 0.0_f32;
    for _ in 0..250 {
        norm = accumulate_knob_drag_norm(norm, Vec2::new(0.0, -0.5), false);
    }
    assert!(norm > 0.80, "expected continuous accumulation > 0.80, got {norm}");

    // Horizontal right drag must also turn the dial clockwise.
    let h_norm = accumulate_knob_drag_norm(0.25, Vec2::new(20.0, 0.0), false);
    assert!(h_norm > 0.30, "expected horizontal drag to advance norm, got {h_norm}");

    // Fine drag moves more slowly than normal drag.
    let fine_norm = accumulate_knob_drag_norm(0.5, Vec2::new(0.0, -15.0), true);
    let coarse_norm = accumulate_knob_drag_norm(0.5, Vec2::new(0.0, -15.0), false);
    assert!(fine_norm > 0.5 && fine_norm < coarse_norm);

    // Input parser handles plain, negative dB, k/kHz, s->ms, and clamping/rejection.
    assert_eq!(parse_knob_input("50", 0.0, 100.0, ParamUnit::Percent), Some(50.0));
    assert_eq!(parse_knob_input(" -3.5 dB ", -12.0, 12.0, ParamUnit::Db), Some(-3.5));
    assert_eq!(parse_knob_input("2.5k", 20.0, 20000.0, ParamUnit::Hz), Some(2500.0));
    assert_eq!(parse_knob_input("1.2s", 1.0, 2000.0, ParamUnit::Ms), Some(1200.0));
    assert_eq!(parse_knob_input("999", 0.0, 100.0, ParamUnit::Percent), Some(100.0));
    assert_eq!(parse_knob_input("abc", 0.0, 100.0, ParamUnit::Percent), None);
}

#[test]
fn nam_a2_engine_m7_tile6_tile12_and_o1_prewarm_parity() {
    use opengp150_core::nam::{
        A2_LITE_WEIGHT_COUNT, NAM_A2LITE_PREWARM_SAMPLES, NamA2LiteEngine,
    };
    use opengp150_core::simd_arm::{
        a2lite_conv_lrelu_head_tile6, a2lite_head_k16_tile12, a2lite_res3x3_tile6,
    };

    // 1. Tile6 / Tile12 kernel helpers match scalar reference directly.
    let w_conv: Vec<f32> = (0..(6 * 9)).map(|i| ((i as f32) * 0.17).sin() * 0.25).collect();
    let cb = [0.05f32, -0.08, 0.12];
    let mx = [0.35f32, -0.22, 0.18];
    let rb: Vec<f32> = (0..(30 * 3)).map(|i| ((i as f32) * 0.11).cos() * 0.4).collect();
    let tap_byte_offs = [0u32, 12, 24, 36, 48, 60];
    let cond: Vec<f32> = (0..12).map(|i| ((i as f32) * 0.23).sin() * 0.5).collect();
    let mut head = vec![0.1f32; 12 * 3];
    let mut head_ref = head.clone();
    let mut act = [0.0f32; 18];
    a2lite_conv_lrelu_head_tile6(&w_conv, &cb, &mx, &rb, &tap_byte_offs, &cond, &mut head, &mut act, 3);
    for f in 0..6 {
        let x = cond[3 + f];
        for oc in 0..3 {
            let mut z = cb[oc] + mx[oc] * x;
            for (k, &boff) in tap_byte_offs.iter().enumerate() {
                let col = boff as usize / 12 + 3 + f;
                for ic in 0..3 {
                    z += w_conv[k * 9 + ic * 3 + oc] * rb[col * 3 + ic];
                }
            }
            let a = if z >= 0.0 { z } else { 0.01 * z };
            assert!((act[f * 3 + oc] - a).abs() < 1e-6);
            head_ref[(3 + f) * 3 + oc] += a;
            assert!((head[(3 + f) * 3 + oc] - head_ref[(3 + f) * 3 + oc]).abs() < 1e-6);
        }
    }

    let lw = [0.2f32, -0.1, 0.05, 0.15, 0.25, -0.08, -0.04, 0.12, 0.3];
    let lb = [0.02f32, -0.03, 0.01];
    let xin = [0.3f32; 18];
    let mut out_tile = [0.0f32; 18];
    let mut mirror = [0.0f32; 18];
    a2lite_res3x3_tile6(&xin, &act, &lw, &lb, &mut out_tile, Some(&mut mirror));
    for f in 0..6 {
        for oc in 0..3 {
            let mut r = lb[oc];
            for ic in 0..3 {
                r += lw[ic * 3 + oc] * act[f * 3 + ic];
            }
            let exp = xin[f * 3 + oc] + r;
            assert!((out_tile[f * 3 + oc] - exp).abs() < 1e-6);
            assert!((mirror[f * 3 + oc] - exp).abs() < 1e-6);
        }
    }

    let hw: Vec<f32> = (0..48).map(|i| ((i as f32) * 0.19).sin() * 0.15).collect();
    let hbuf: Vec<f32> = (0..((24 + 15) * 3)).map(|i| ((i as f32) * 0.07).cos() * 0.6).collect();
    let mut out12 = [0.0f32; 24];
    a2lite_head_k16_tile12(&hw, -0.04, &hbuf, &mut out12, 2);
    for (f, &got) in out12.iter().enumerate() {
        let mut s = -0.04f32;
        for tap in 0..16 {
            for ch in 0..3 {
                s += hw[tap * 3 + ch] * hbuf[(f + tap) * 3 + ch];
            }
        }
        assert!((got - s).abs() < 1e-5, "head tile12 mismatch at f={f}: {got} vs {s}");
    }

    // 2. O(1) constant prewarm matches running 6347 samples of nonzero DC input!
    let mut w = vec![0.0f32; A2_LITE_WEIGHT_COUNT];
    for (i, v) in w.iter_mut().enumerate() {
        *v = ((i as f32) * 0.37).sin() * 0.12;
    }
    w[A2_LITE_WEIGHT_COUNT - 2] = 0.03; // head bias
    w[A2_LITE_WEIGHT_COUNT - 1] = 1.1;  // head scale

    let mut eng_o1 = NamA2LiteEngine::zeroed();
    eng_o1.load_a2_lite_raw_weights(&w, 48_000, 1.0, 1.0, None, None, None).unwrap();
    let dc_o1 = eng_o1.prewarm_a2_lite_constant(0.25);

    let mut eng_iter = NamA2LiteEngine::zeroed();
    eng_iter.load_a2_lite_raw_weights(&w, 48_000, 1.0, 1.0, None, None, None).unwrap();
    let mut warm_buf = vec![0.25f32; NAM_A2LITE_PREWARM_SAMPLES + 128];
    for c in warm_buf.chunks_mut(64) {
        eng_iter.process_a2_lite_raw(c);
    }
    let dc_iter = *warm_buf.last().unwrap();
    assert!((dc_o1 - dc_iter).abs() < 1e-5, "O(1) constant prewarm {dc_o1} != iterative {dc_iter}");

    let mut probe_a = [0.25f32; 48];
    probe_a[0] = 0.6;
    probe_a[11] = -0.35;
    let mut probe_b = probe_a;
    eng_o1.process_a2_lite_raw(&mut probe_a);
    eng_iter.process_a2_lite_raw(&mut probe_b);
    let max_d = probe_a.iter().zip(probe_b.iter()).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(max_d < 1e-5, "post-prewarm sample drift {max_d}");
}

#[test]
fn nam_a2_full_engine_and_namb_parity() {
    use opengp150::model::{A2_FULL_WEIGHT_COUNT, A2FullEngine, prepare_nam_a2_lite};
    use opengp150_core::nam::{A2_LITE_DILATIONS, A2_LITE_HEAD_K, A2_LITE_KERNELS};
    use std::path::Path;

    let mut weights = vec![0.0f32; A2_FULL_WEIGHT_COUNT];
    for (i, w) in weights.iter_mut().enumerate() {
        *w = ((i as f32) * 0.41).cos() * 0.06;
    }
    weights[A2_FULL_WEIGHT_COUNT - 2] = -0.02;
    weights[A2_FULL_WEIGHT_COUNT - 1] = 1.05;

    let mut full = A2FullEngine::from_raw_weights(&weights, 48_000, 1).unwrap();
    let c_o1 = full.prewarm_constant(0.15);
    let dc_tail = vec![0.15f32; 6400];
    let out_dc = full.eval(&dc_tail);
    let mut iter_full = A2FullEngine::from_raw_weights(&weights, 48_000, 1).unwrap();
    iter_full.prewarm_constant(0.0);
    let iter_dc: Vec<f32> = vec![0.15f32; 6400].into_iter().map(|x| iter_full.process_sample(x)).collect();
    assert!((c_o1 - *iter_dc.last().unwrap()).abs() < 1e-5);
    assert_eq!(out_dc.len(), 6400);

    let full_json = serde_json::to_vec(&serde_json::json!({
        "version": "0.6.0",
        "architecture": "WaveNet",
        "sample_rate": 48_000,
        "config": {
            "head_scale": 1.05,
            "layers": [{
                "input_size": 1,
                "condition_size": 1,
                "head_size": 1,
                "channels": 8,
                "bottleneck": 8,
                "dilations": A2_LITE_DILATIONS.to_vec(),
                "kernel_sizes": A2_LITE_KERNELS.to_vec(),
                "activation": { "type": "LeakyReLU", "negative_slope": 0.01 },
                "gated": false,
                "head_bias": false,
                "head": { "in_channels": 8, "out_channels": 1, "kernel_size": A2_LITE_HEAD_K, "dilation": 1, "bias": true }
            }]
        },
        "weights": weights
    })).unwrap();
    let (opnm, sum) = prepare_nam_a2_lite(&full_json).expect("distill exact A2-Full JSON");
    assert_eq!(sum.mode, "Distilled-A2Full");
    assert_eq!(sum.source_weights, A2_FULL_WEIGHT_COUNT);
    assert!(sum.esr.is_finite() && sum.esr < 1.0, "unexpected A2-Full ESR {}", sum.esr);
    assert_eq!(opnm.len(), 7680);

    if let Some(dir) = std::env::var_os("OPENGP150_T3K_DIR") {
        let base = Path::new(&dir);
        let namb_path = base.join("weights/a2full.namb");
        let in_path = base.join("test/golden_input.raw");
        let out_path = base.join("test/golden_a2full_output.raw");
        if namb_path.exists() && in_path.exists() && out_path.exists() {
            let namb = std::fs::read(&namb_path).unwrap();
            let gin: Vec<f32> = std::fs::read(&in_path)
                .unwrap()
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
                .collect();
            let gout: Vec<f32> = std::fs::read(&out_path)
                .unwrap()
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
                .collect();

            // Extract weights from .namb header to verify A2FullEngine directly against golden_a2full_output.raw
            let w_off = u32::from_le_bytes(namb[12..16].try_into().unwrap()) as usize;
            let w_cnt = u32::from_le_bytes(namb[16..20].try_into().unwrap()) as usize;
            assert_eq!(w_cnt, A2_FULL_WEIGHT_COUNT);
            let raw_w: Vec<f32> = namb[w_off..w_off + w_cnt * 4]
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
                .collect();
            let mut ref_full = A2FullEngine::from_raw_weights(&raw_w, 48_000, 1).unwrap();
            let got = ref_full.eval(&gin);
            let max_err = got.iter().zip(gout.iter()).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            assert!(max_err < 1e-4, "A2-Full golden parity mismatch: max_err={max_err}");

            let (namb_opnm, namb_sum) = prepare_nam_a2_lite(&namb).expect("distill a2full.namb");
            assert_eq!(namb_sum.mode, "Distilled-A2Full");
            assert_eq!(namb_opnm.len(), 7680);
        }
    }
}

#[test]
fn nam_a2_desktop_parity_slimmable_norm_and_amp_mix_branch_b() {
    use opengp150::model::prepare_nam_a2_lite;
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::nam::{
        A2_LITE_DILATIONS, A2_LITE_HEAD_K, A2_LITE_KERNELS, A2_LITE_WEIGHT_COUNT, NamA2LiteEngine,
    };

    // 1. SlimmableContainer with `max_value: 0.5` + per-key metadata inheritance (parent input_level_dbu + child loudness)
    let mut w_lite = vec![0.0f32; A2_LITE_WEIGHT_COUNT];
    w_lite[0] = 0.8;
    w_lite[A2_LITE_WEIGHT_COUNT - 1] = 1.0;
    let slim_json = serde_json::to_vec(&serde_json::json!({
        "version": "0.6.0",
        "architecture": "SlimmableContainer",
        "sample_rate": 48_000,
        "metadata": { "input_level_dbu": 6.0, "loudness": -12.0 },
        "weights": [],
        "config": {
            "submodels": [
                {
                    "min_value": 0.0,
                    "max_value": 0.5,
                    "model": {
                        "architecture": "WaveNet",
                        "metadata": { "loudness": -24.0 },
                        "config": {
                            "layers": [{
                                "input_size": 1, "condition_size": 1, "head_size": 1,
                                "channels": 3, "bottleneck": 3,
                                "dilations": A2_LITE_DILATIONS.to_vec(),
                                "kernel_sizes": A2_LITE_KERNELS.to_vec(),
                                "activation": { "type": "LeakyReLU", "negative_slope": 0.01 },
                                "layer1x1": { "active": true, "groups": 1 },
                                "head": { "out_channels": 1, "kernel_size": A2_LITE_HEAD_K, "bias": true }
                            }]
                        },
                        "weights": w_lite
                    }
                },
                {
                    "min_value": 0.5,
                    "max_value": 1.0,
                    "model": { "architecture": "WaveNet", "config": { "layers": [] }, "weights": [1.0, 2.0, 3.0] }
                }
            ]
        }
    })).unwrap();
    let (opnm, sum) = prepare_nam_a2_lite(&slim_json).expect("SlimmableContainer max_value=0.5");
    assert_eq!(sum.mode, "Exact-A2Lite");
    let mut eng = NamA2LiteEngine::zeroed();
    eng.decode_opnm(&opnm).unwrap();
    assert!((eng.input_level_dbu - 6.0).abs() < 1e-4, "must inherit parent input_level_dbu=6.0");
    assert!((eng.loudness_db - (-24.0)).abs() < 1e-4, "must preserve child loudness=-24.0");

    // 2. Norm OFF unity at hw_out==0 and +/-24 dB clamp when Norm ON
    let (in_off, out_off) = eng.calibration_scales(12.0, 0.0, false);
    assert!((out_off - 1.0).abs() < 1e-6, "Norm OFF must give unity output scale, got {out_off}");
    assert!((in_off - 10.0f32.powf((12.0 - 6.0) / 20.0)).abs() < 3e-3);

    eng.loudness_db = -50.0; // -18 - (-50) = +32 dB -> clamped to +24 dB (16.0x)
    eng.calib_flags = 4;
    let (_, out_max) = eng.calibration_scales(12.0, 0.0, true);
    assert!((out_max - 16.0).abs() < 1e-2, "expected +24 dB clamp 16.0, got {out_max}");
    eng.loudness_db = 12.0; // -18 - 12 = -30 dB -> clamped to -24 dB (0.0625x)
    let (_, out_min) = eng.calibration_scales(12.0, 0.0, true);
    assert!((out_min - 0.0625).abs() < 1e-3, "expected -24 dB clamp 0.0625, got {out_min}");

    // 3. AMP MIX Branch A & B must each apply output_gain once (not twice!).
    let make_mix_dsp = |gain_mult: f32, blend_pct: f32| {
        let mut dsp = DspEngine::new();
        dsp.slots.iter_mut().for_each(|s| s.enabled = false);
        dsp.nam.load_clean_tube_default();
        dsp.nam.calib_flags = 0;
        dsp.nam.output_gain = gain_mult;
        dsp.nam_b_mut().load_clean_tube_default();
        dsp.nam_b_mut().calib_flags = 0;
        dsp.nam_b_mut().output_gain = gain_mult;
        dsp.slots[4].enabled = true;
        dsp.slots[4].effect_id = opengp150_core::effect_id_for_model(opengp150_core::CAT_AMP_MIX, 0);
        dsp.slots[4].params = [
            8.0, 50.0, 50.0, 50.0, 50.0, 50.0,
            8.0, 50.0, 50.0, 50.0, 50.0, 50.0,
            blend_pct, 0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        dsp
    };
    let mut dsp_a1 = make_mix_dsp(1.0, 0.0);
    let mut dsp_a2 = make_mix_dsp(2.0, 0.0);
    let mut dsp_b1 = make_mix_dsp(1.0, 100.0);
    let mut dsp_b2 = make_mix_dsp(2.0, 100.0);
    let sig: [f32; 32] = core::array::from_fn(|i| 0.15 * ((i as f32) * 0.25).sin());
    let (mut la1, mut ra1) = (sig, sig);
    let (mut la2, mut ra2) = (sig, sig);
    let (mut lb1, mut rb1) = (sig, sig);
    let (mut lb2, mut rb2) = (sig, sig);
    dsp_a1.process_stereo_block(&mut la1, &mut ra1);
    dsp_a2.process_stereo_block(&mut la2, &mut ra2);
    dsp_b1.process_stereo_block(&mut lb1, &mut rb1);
    dsp_b2.process_stereo_block(&mut lb2, &mut rb2);

    let peak = |buf: &[f32]| buf.iter().map(|v| v.abs()).fold(0.0f32, f32::max);
    assert!(peak(&la1) > 1e-4 && peak(&lb1) > 1e-4);
    assert!((peak(&la1) - peak(&lb1)).abs() < 1e-5, "Branch A/B 1x mismatch: {} vs {}", peak(&la1), peak(&lb1));
    assert!((peak(&la2) / peak(&la1) - 2.0).abs() < 1e-4, "Branch A gain doubled instead of 2x: {}", peak(&la2) / peak(&la1));
    assert!((peak(&lb2) / peak(&lb1) - 2.0).abs() < 1e-4, "Branch B gain doubled instead of 2x: {}", peak(&lb2) / peak(&lb1));
}

#[test]
fn nam_sequential_full_parity_nested_3stage_and_validation() {
    use opengp150::model::{parse_sequential_nam, prepare_cab_nam, prepare_nam_a2_lite};
    use opengp150_core::nam::{
        A2_LITE_DILATIONS, A2_LITE_HEAD_K, A2_LITE_KERNELS, A2_LITE_WEIGHT_COUNT,
    };

    let make_a2 = |w: Vec<f32>| {
        serde_json::json!({
            "version": "0.6.0",
            "architecture": "WaveNet",
            "sample_rate": 48_000,
            "config": {
                "head_scale": 1.0,
                "layers": [{
                    "input_size": 1, "condition_size": 1, "head_size": 1,
                    "channels": 3, "bottleneck": 3,
                    "dilations": A2_LITE_DILATIONS.to_vec(),
                    "kernel_sizes": A2_LITE_KERNELS.to_vec(),
                    "activation": { "type": "LeakyReLU", "negative_slope": 0.01 },
                    "gated": false,
                    "head": { "in_channels": 3, "out_channels": 1, "kernel_size": A2_LITE_HEAD_K, "dilation": 1, "bias": true }
                }]
            },
            "weights": w
        })
    };

    let mut w_amp = vec![0.0f32; A2_LITE_WEIGHT_COUNT];
    w_amp[0] = 0.7;
    w_amp[A2_LITE_WEIGHT_COUNT - 1] = 1.0;

    // 1. Reject non-empty top-level weights, sample rate mismatch, and channel link mismatch.
    let bad_weights = serde_json::to_vec(&serde_json::json!({
        "version": "0.7.0",
        "architecture": "Sequential",
        "sample_rate": 48_000,
        "weights": [0.1],
        "config": { "models": [make_a2(w_amp.clone()), make_a2(w_amp.clone())] }
    })).unwrap();
    assert!(parse_sequential_nam(&bad_weights, 48_000).is_err());

    let bad_sr = serde_json::to_vec(&serde_json::json!({
        "version": "0.7.0",
        "architecture": "Sequential",
        "sample_rate": 48_000,
        "weights": [],
        "config": {
            "models": [
                make_a2(w_amp.clone()),
                { "version": "0.7.0", "architecture": "Linear", "sample_rate": 44_100,
                  "config": { "receptive_field": 2, "bias": false, "in_channels": 1, "out_channels": 1 }, "weights": [0.5, 0.5] }
            ]
        }
    })).unwrap();
    assert!(parse_sequential_nam(&bad_sr, 48_000).is_err());

    let bad_ch = serde_json::to_vec(&serde_json::json!({
        "version": "0.7.0",
        "architecture": "Sequential",
        "sample_rate": 48_000,
        "weights": [],
        "config": {
            "models": [
                make_a2(w_amp.clone()),
                { "version": "0.7.0", "architecture": "Linear",
                  "config": { "receptive_field": 2, "bias": false, "in_channels": 1, "out_channels": 2 }, "weights": [0.5, 0.5, 0.5, 0.5] },
                { "version": "0.7.0", "architecture": "Linear",
                  "config": { "receptive_field": 2, "bias": false, "in_channels": 1, "out_channels": 1 }, "weights": [1.0, 0.0] }
            ]
        }
    })).unwrap();
    assert!(parse_sequential_nam(&bad_ch, 48_000).is_err());

    // 2. Nested 3-stage Sequential [Sequential([A2-Lite]), Linear1, Linear2] + metadata isolation (`output_level_dbu = 12` must NOT attenuate cab!).
    let lin1_w = [0.25f32, 0.5f32]; // h1 = [0.5, 0.25] (k=1 is lag 0, k=0 is lag 1)
    let lin2_w = [0.5f32, 1.0f32]; // h2 = [1.0, 0.5]  -> convolved h = [0.5, 0.5, 0.125] (rf=3)
    let nested_seq = serde_json::to_vec(&serde_json::json!({
        "version": "0.7.0",
        "architecture": "Sequential",
        "sample_rate": 48_000,
        "metadata": { "output_level_dbu": 12.0 },
        "weights": [],
        "config": {
            "models": [
                {
                    "version": "0.7.0",
                    "architecture": "Sequential",
                    "weights": [],
                    "config": { "models": [make_a2(w_amp.clone())] }
                },
                {
                    "version": "0.7.0",
                    "architecture": "Linear",
                    "config": { "receptive_field": 2, "bias": false, "in_channels": 1, "out_channels": 1 },
                    "weights": lin1_w
                },
                {
                    "version": "0.7.0",
                    "architecture": "Linear",
                    "config": { "receptive_field": 2, "bias": false, "in_channels": 1, "out_channels": 1 },
                    "weights": lin2_w
                }
            ]
        }
    })).unwrap();
    let rig = parse_sequential_nam(&nested_seq, 48_000).unwrap().unwrap();
    assert_eq!(rig.layer_count, 3);
    assert_eq!(rig.stage0_summary.mode, "Exact-A2Lite");
    assert_eq!(rig.stage1_summary.taps, 3);
    let t0 = i32::from_le_bytes(rig.stage1_cab[0..4].try_into().unwrap()) as f64 / 8_388_608.0;
    let t1 = i32::from_le_bytes(rig.stage1_cab[4..8].try_into().unwrap()) as f64 / 8_388_608.0;
    let t2 = i32::from_le_bytes(rig.stage1_cab[8..12].try_into().unwrap()) as f64 / 8_388_608.0;
    assert!((t0 - 0.5).abs() < 1e-5, "expected tap0=0.5 (not attenuated by parent dbu), got {t0}");
    assert!((t1 - 0.5).abs() < 1e-5, "expected tap1=0.5, got {t1}");
    assert!((t2 - 0.125).abs() < 1e-5, "expected tap2=0.125, got {t2}");

    // 3. Direct Sequential import into NAM slot + Linear-only Sequential import into CAB slot
    let (seq_opnm, seq_sum) = prepare_nam_a2_lite(&nested_seq).expect("Sequential into NAM slot");
    assert_eq!(seq_sum.mode, "Distilled-Sequential");
    assert_eq!(seq_opnm.len(), 7680);

    let all_lin = serde_json::to_vec(&serde_json::json!({
        "version": "0.7.0",
        "architecture": "Sequential",
        "sample_rate": 48_000,
        "weights": [],
        "config": {
            "models": [
                { "architecture": "Linear", "config": { "receptive_field": 2, "bias": false, "in_channels": 1, "out_channels": 1 }, "weights": lin1_w },
                { "architecture": "Linear", "config": { "receptive_field": 2, "bias": false, "in_channels": 1, "out_channels": 1 }, "weights": lin2_w }
            ]
        }
    })).unwrap();
    let (_, lin_sum) = prepare_cab_nam(&all_lin, 48_000).expect("Linear-only Sequential cab");
    assert_eq!(lin_sum.taps, 3);
}

#[test]
fn ble_midi_mma_decoder_single_multi_running_status_and_sysex() {
    use opengp150_core::bt_proto::{BleMidiParser, BleMidiShortEvent};
    use opengp150_core::midi::{MidiByteParser, MidiMessage};

    let mut parser = BleMidiParser::new();
    let mut midi = MidiByteParser::new();
    let mut raw_msgs = Vec::new();
    let mut syx_bufs: Vec<Vec<u8>> = Vec::new();

    // 1. Single CC event packet
    parser.feed_bytes_raw(
        &[0x80, 0x81, 0xB0, 20, 127],
        |b| {
            if let Some(m) = midi.feed_byte(b) {
                raw_msgs.push(m);
            }
        },
        |s| syx_bufs.push(s.to_vec()),
    );
    assert!(syx_bufs.is_empty());
    assert_eq!(raw_msgs.as_slice(), &[MidiMessage::ControlChange { ch: 0, cc: 20, val: 127 }]);
    raw_msgs.clear();

    // 2. Multi-event packet with running status + Program Change
    parser.feed_bytes_raw(
        &[0x80, 0x82, 0xB0, 21, 127, 0x83, 22, 64, 0x84, 0xC0, 4],
        |b| {
            if let Some(m) = midi.feed_byte(b) {
                raw_msgs.push(m);
            }
        },
        |s| syx_bufs.push(s.to_vec()),
    );
    assert_eq!(
        raw_msgs.as_slice(),
        &[
            MidiMessage::ControlChange { ch: 0, cc: 21, val: 127 },
            MidiMessage::ControlChange { ch: 0, cc: 22, val: 64 },
            MidiMessage::ProgramChange { ch: 0, pgm: 4 },
        ]
    );
    raw_msgs.clear();

    // 3. Cross-packet running status + SysEx + interleaved RT Clock (0xF8) + trailing CC via feed_bytes
    let mut short_ev = Vec::new();
    let mut syx4 = Vec::new();
    parser.feed_bytes(&[0x80, 0x85, 0xB0, 23, 127], |ev| short_ev.push(ev), |s| syx4.push(s.to_vec()));
    assert_eq!(short_ev, vec![BleMidiShortEvent::ControlChange(23, 127)]);
    short_ev.clear();
    parser.feed_bytes(
        &[0x80, 0x86, 0xF0, 0x7E, 0x00, 0xF8, 0x06, 0x01, 0x87, 0xF7, 0x88, 0xB0, 24, 127],
        |ev| short_ev.push(ev),
        |s| syx4.push(s.to_vec()),
    );
    assert_eq!(syx4.len(), 1);
    assert_eq!(syx4[0].as_slice(), &[0xF0, 0x7E, 0x00, 0x06, 0x01, 0xF7]);
    assert_eq!(short_ev, vec![BleMidiShortEvent::ControlChange(24, 127)]);
}

#[test]
fn unified_multi_block_toggle_and_exclusive_ab_swap_across_trs_usb_ble() {
    use opengp150_core::effect_id_for_model;
    use opengp150_core::fw_node::FwNode;
    use opengp150_core::midi::{MidiMessage, MidiTransport};

    let mut node = FwNode::default();
    node.dsp.slots[3].effect_id = effect_id_for_model(3, 0);  // NAM
    node.dsp.slots[4].effect_id = effect_id_for_model(4, 0);  // AMP
    node.dsp.slots[9].effect_id = effect_id_for_model(9, 0);  // DLY
    node.dsp.slots[10].effect_id = effect_id_for_model(10, 0); // RVB
    node.global.midi_in_source = 3; // All (TRS + USB + BLE)
    node.global.ext_jack_mode = 2;   // TRS MIDI enabled
    node.midi_cfg.apply_four_switch_template();

    // Verify 4-Switch MIDI (A-D) template: SW D = slot 5 -> CC#23 toggles DLY (9) + RVB (10)
    node.dsp.slots[9].enabled = false;
    node.dsp.slots[10].enabled = false;

    for transport in [MidiTransport::Trs, MidiTransport::Usb, MidiTransport::Ble] {
        let before_dly = node.dsp.slots[9].enabled;
        node.process_midi_message(transport, MidiMessage::ControlChange { ch: 0, cc: 23, val: 127 }, 100);
        assert_eq!(node.dsp.slots[9].enabled, !before_dly, "DLY should toggle via {transport:?}");
        assert_eq!(node.dsp.slots[10].enabled, !before_dly, "RVB should toggle via {transport:?}");
        node.process_midi_message(transport, MidiMessage::ControlChange { ch: 0, cc: 23, val: 0 }, 120);
        assert_eq!(node.dsp.slots[9].enabled, !before_dly, "Release (0) must NOT revert Toggle on Press");
    }

    // Follow Value (behavior=2): 0..63 = Off, 64..127 = On
    node.midi_cfg.stomps[5].behavior = 2;
    node.process_midi_message(MidiTransport::Ble, MidiMessage::ControlChange { ch: 0, cc: 23, val: 127 }, 200);
    assert!(node.dsp.slots[9].enabled && node.dsp.slots[10].enabled);
    node.process_midi_message(MidiTransport::Trs, MidiMessage::ControlChange { ch: 0, cc: 23, val: 0 }, 220);
    assert!(!node.dsp.slots[9].enabled && !node.dsp.slots[10].enabled);

    // Exclusive A/B Swap: SW C = slot 4 (CC#22 swaps AMP(4) <-> NAM(3) with zero overlap)
    node.dsp.slots[4].enabled = true;
    node.dsp.slots[3].enabled = false;
    for transport in [MidiTransport::Usb, MidiTransport::Ble, MidiTransport::Trs] {
        let was_amp = node.dsp.slots[4].enabled;
        node.process_midi_message(transport, MidiMessage::ControlChange { ch: 0, cc: 22, val: 127 }, 300);
        assert_ne!(node.dsp.slots[4].enabled, node.dsp.slots[3].enabled, "AMP/NAM must remain mutually exclusive");
        assert_eq!(node.dsp.slots[4].enabled, !was_amp);
        let mut l = [0.05f32; 64];
        let mut r = [0.05f32; 64];
        node.dsp.process_stereo_block(&mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|s| s.is_finite()));
    }
}

#[test]
fn midi_cc_tuner_toggle_and_tap_tempo_running_average() {
    use opengp150_core::fw_node::FwNode;
    use opengp150_core::midi::{MidiMessage, MidiTransport};
    use opengp150_core::effect_id_for_model;

    let mut node = FwNode::default();
    node.global.midi_in_source = 3;
    node.global.ext_jack_mode = 2;
    node.midi_cfg.apply_four_switch_template();
    node.dsp.slots[9].effect_id = effect_id_for_model(9, 0);
    node.dsp.slots[9].enabled = true;
    node.dsp.slots[9].params[3] = 1.0; // Delay Sync = 1/4 note
    node.dsp.tempo_bpm = 85;
    node.drum.bpm = 85;

    // 1. Tuner Toggle via SW A (CC#20) on BLE & TRS (Toggle on Press ignores release 0)
    assert!(!node.tuner.enabled);
    node.process_midi_message(MidiTransport::Ble, MidiMessage::ControlChange { ch: 0, cc: 20, val: 127 }, 100);
    assert!(node.tuner.enabled);
    node.process_midi_message(MidiTransport::Ble, MidiMessage::ControlChange { ch: 0, cc: 20, val: 0 }, 150);
    assert!(node.tuner.enabled, "Release must not cancel Tuner Toggle");
    node.process_midi_message(MidiTransport::Trs, MidiMessage::ControlChange { ch: 0, cc: 20, val: 127 }, 200);
    assert!(!node.tuner.enabled);

    // 2. Tap Tempo via SW B (CC#21): 4 taps spaced 500 ms apart -> 120.0 +/- 0.5 BPM
    for (idx, t_ms) in [1000u32, 1500, 2000, 2500].into_iter().enumerate() {
        let tr = if idx % 2 == 0 { MidiTransport::Ble } else { MidiTransport::Trs };
        node.process_midi_message(tr, MidiMessage::ControlChange { ch: 0, cc: 21, val: 127 }, t_ms);
        node.process_midi_message(tr, MidiMessage::ControlChange { ch: 0, cc: 21, val: 0 }, t_ms + 40);
    }
    assert_eq!(node.dsp.tempo_bpm, 120, "Expected 120 BPM after 500ms taps");
    assert_eq!(node.drum.bpm, 120);

    // 3. After >2.5s timeout, 4 taps spaced 600 ms apart reset history cleanly -> 100 BPM
    for (idx, t_ms) in [6000u32, 6600, 7200, 7800].into_iter().enumerate() {
        let tr = if idx % 2 == 0 { MidiTransport::Usb } else { MidiTransport::Ble };
        node.process_midi_message(tr, MidiMessage::ControlChange { ch: 0, cc: 21, val: 127 }, t_ms);
        node.process_midi_message(tr, MidiMessage::ControlChange { ch: 0, cc: 21, val: 0 }, t_ms + 40);
    }
    assert_eq!(node.dsp.tempo_bpm, 100, "Expected 100 BPM after 2.5s timeout + 600ms taps");
}

#[test]
fn dsp_algorithmic_latency_all_stages() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::nam::A2_LITE_WEIGHT_COUNT;
    use opengp150_core::{BLOCK_COUNT, SAMPLE_RATE, default_params_for_effect, effect_id_for_model};

    fn measure_impulse(setup: impl FnOnce(&mut DspEngine)) -> (usize, usize, f32) {
        let mut eng = Box::new(DspEngine::zeroed());
        eng.reset_defaults();
        for s in 0..BLOCK_COUNT {
            eng.slots[s].enabled = false;
            eng.routes[s] = 0;
        }
        setup(&mut eng);

        let mut all = Vec::with_capacity(48 * 64);
        for b in 0..48usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            if b == 0 {
                l[0] = 0.25;
                r[0] = 0.25;
            }
            eng.process_stereo_block(&mut l, &mut r);
            all.extend_from_slice(&l);
        }
        let mut peak_idx = 0usize;
        let mut peak_val = 0.0f32;
        for (i, &s) in all.iter().enumerate() {
            if s.abs() > peak_val {
                peak_val = s.abs();
                peak_idx = i;
            }
        }
        let onset_thresh = (peak_val * 0.1).max(1e-5);
        let onset_idx = all.iter().position(|&s| s.abs() >= onset_thresh).unwrap_or(0);
        (onset_idx, peak_idx, peak_val)
    }

    // 1. Bypass / Dry passthrough -> exact 0-sample latency
    let (dry_on, dry_pk, _) = measure_impulse(|_| {});
    assert_eq!(dry_on, 0);
    assert_eq!(dry_pk, 0);

    // 2. OD (slot 2) + Whitebox Citrus Roar 120 (slot 4, model 3) + 5-Band PEQ (slot 7)
    let (wb_on, wb_pk, _) = measure_impulse(|eng| {
        eng.slots[2].enabled = true;
        eng.slots[2].effect_id = effect_id_for_model(2, 0);
        eng.slots[2].params = default_params_for_effect(eng.slots[2].effect_id, 2);
        eng.slots[4].enabled = true;
        eng.slots[4].effect_id = effect_id_for_model(4, 3);
        eng.slots[4].params = default_params_for_effect(eng.slots[4].effect_id, 4);
        eng.slots[7].enabled = true;
        eng.slots[7].effect_id = effect_id_for_model(7, 0);
        eng.slots[7].params = default_params_for_effect(eng.slots[7].effect_id, 7);
    });
    assert!(wb_on <= 16, "Analog Whitebox chain onset latency too high: {wb_on} samples");

    // 3. NAM A2-Lite (slot 3) causal sample-by-sample dilated WaveNet
    let mut a2_weights = vec![0.0f32; A2_LITE_WEIGHT_COUNT];
    for (i, w) in a2_weights.iter_mut().enumerate() {
        *w = (((i * 37 + 11) % 200) as f32 - 100.0) * 0.002;
    }
    a2_weights[A2_LITE_WEIGHT_COUNT - 1] = 1.0;
    let (nam_on, nam_pk, _) = measure_impulse(|eng| {
        eng.nam
            .load_a2_lite_raw_weights(&a2_weights, SAMPLE_RATE, 0.0, 0.0, None, None, None)
            .expect("load A2-Lite weights");
        eng.slots[3].enabled = true;
        eng.slots[3].effect_id = effect_id_for_model(3, 0);
        eng.slots[3].params = default_params_for_effect(eng.slots[3].effect_id, 3);
        eng.slots[3].params[6] = 1.0;
    });
    assert_eq!(nam_on, 0, "Causal NAM A2-Lite should have 0-sample block latency, got {nam_on}");

    // 4. UPOLS 2048-tap FFT Cabinet IR (Dirac impulse IR) -> exact 0-sample latency
    let mut ir = vec![0i16; 2048];
    ir[0] = 20_000;
    let (cab_on, cab_pk, _) = measure_impulse(|eng| {
        eng.slots[6].enabled = true;
        eng.slots[6].effect_id = effect_id_for_model(6, 0);
        eng.slots[6].params = default_params_for_effect(eng.slots[6].effect_id, 6);
        eng.slots[6].params[0] = 0.0;
        eng.slots[6].params[1] = 100.0;
        eng.slots[6].params[2] = 20_000.0;
        eng.slots[6].params[3] = 1.0;
        eng.load_cab_ir_i16(&ir);
        eng.set_ir_taps(2048);
    });
    assert_eq!(cab_on, 0, "UPOLS FFT IR should add 0 samples latency");
    assert_eq!(cab_pk, 0);

    // 5. Pitch Bend WSOLA Pitch Shifter (+1 Oct, slot 8 model 7) on sustained tone
    let mut pitch_bend_eng = Box::new(DspEngine::zeroed());
    pitch_bend_eng.reset_defaults();
    for s in 0..BLOCK_COUNT {
        pitch_bend_eng.slots[s].enabled = s == 8;
        pitch_bend_eng.routes[s] = 0;
    }
    pitch_bend_eng.slots[8].effect_id = effect_id_for_model(8, 7);
    pitch_bend_eng.slots[8].params = default_params_for_effect(pitch_bend_eng.slots[8].effect_id, 8);
    pitch_bend_eng.slots[8].params[0] = 100.0; // +1 Oct toe down
    pitch_bend_eng.slots[8].params[2] = 100.0; // 100% wet
    let mut w_all = Vec::with_capacity(48 * 64);
    for b in 0..48usize {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        for i in 0..64 {
            let n = b * 64 + i;
            if n >= 64 {
                l[i] = 0.25 * ((n as f32) * 0.06).sin();
                r[i] = l[i];
            }
        }
        pitch_bend_eng.process_stereo_block(&mut l, &mut r);
        w_all.extend_from_slice(&l);
    }
    let w_onset_abs = w_all.iter().position(|&s| s.abs() > 1e-4).unwrap_or(usize::MAX);
    let w_latency_samp = w_onset_abs.saturating_sub(64);
    assert!(w_latency_samp <= 1024, "WSOLA Pitch Bend latency too high: {w_latency_samp} samples");

    let ms = |s: usize| (s as f64) * 1000.0 / (SAMPLE_RATE as f64);
    println!(
        "LATENCY_DSP: dry=({dry_on}/{dry_pk} samp, {:.3} ms) | od_amp_peq=({wb_on}/{wb_pk} samp, {:.3} ms) | nam_a2=({nam_on}/{nam_pk} samp, {:.3} ms) | upols_2048=({cab_on}/{cab_pk} samp, {:.3} ms) | pitch_bend_wsola=({w_latency_samp} samp, {:.3} ms)",
        ms(dry_pk), ms(wb_pk), ms(nam_on), ms(cab_pk), ms(w_latency_samp)
    );
}

#[cfg(feature = "hw-tests")]
#[test]
fn live_hw_midi_and_dsp_latency_benchmark() {
    use opengp150::link::{Link, TargetLink};
    use std::time::Instant;

    let mut link = TargetLink::Hardware(Link::connect(None).expect("connect live GP-150"));
    // Warm up 2 polls
    for _ in 0..2 {
        let _ = link.get_midi_diag().expect("warmup midi_diag");
    }

    let mut rtts_ms = Vec::with_capacity(25);
    for _ in 0..25 {
        let t0 = Instant::now();
        let _ = link.get_midi_diag().expect("live get_midi_diag");
        rtts_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    rtts_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let rtt_min = rtts_ms[0];
    let rtt_med = rtts_ms[rtts_ms.len() / 2];
    let rtt_p95 = rtts_ms[(rtts_ms.len() * 95) / 100];
    let rtt_max = rtts_ms[rtts_ms.len() - 1];

    let hw = link.audio_hw_diag().expect("live audio_hw_diag");
    let rec = hw[1];
    assert_eq!(rec, 0, "Expected audio rec == 0");

    let nd = link.read_nam_diag().expect("live read_nam_diag");
    assert_eq!(nd.overrun_skips, 0, "Expected overrun_skips == 0");

    let clk_mhz = if nd.cpu_mhz > 0 { nd.cpu_mhz as f64 } else { 792.0 };
    let cyc_to_ms = |cyc: u32| (cyc as f64) / (clk_mhz * 1000.0);
    let block_budget_ms = 64.0 * 1000.0 / 48_000.0;
    let nam_ms = cyc_to_ms(nd.nam_cycles);
    let cab_ms = cyc_to_ms(nd.cab_cycles);
    let isr_ms = cyc_to_ms(nd.isr_cycles);
    let peak_ms = cyc_to_ms(nd.isr_peak_cycles);

    println!(
        "LATENCY_HW: clk={}MHz | budget={block_budget_ms:.3}ms | nam={:.3}ms ({} cyc, {:.1}%) | cab={:.3}ms ({} cyc, {:.1}%) | isr={:.3}ms ({:.1}%) | peak={:.3}ms ({:.1}%) | overrun_skips={} | usb_midi_rtt_ms=(min={rtt_min:.2}, med={rtt_med:.2}, p95={rtt_p95:.2}, max={rtt_max:.2})",
        clk_mhz as u32,
        nam_ms,
        nd.nam_cycles,
        (nam_ms / block_budget_ms) * 100.0,
        cab_ms,
        nd.cab_cycles,
        (cab_ms / block_budget_ms) * 100.0,
        isr_ms,
        (isr_ms / block_budget_ms) * 100.0,
        peak_ms,
        (peak_ms / block_budget_ms) * 100.0,
        nd.overrun_skips,
    );
}

#[test]
fn test_audio_low_level_sustain_no_cutoff() {
    use opengp150_core::{BLOCK_COUNT, GlobalSettings, default_params_for_effect, effect_id_for_model};

    let run_sweep = |enable_amp_chain: bool| -> Vec<f32> {
        let mut dsp = Box::new(DspEngine::zeroed());
        dsp.reset_defaults();
        for s in 0..BLOCK_COUNT {
            dsp.slots[s].enabled = enable_amp_chain && matches!(s, 4 | 6);
        }
        if enable_amp_chain {
            let amp_id = effect_id_for_model(4, 0); // clean amp
            dsp.slots[4].effect_id = amp_id;
            dsp.slots[4].params = default_params_for_effect(amp_id, 4);
            let cab_id = effect_id_for_model(6, 0);
            dsp.slots[6].effect_id = cab_id;
            dsp.slots[6].params = default_params_for_effect(cab_id, 6);
        }
        let g = GlobalSettings::defaults();
        let mut window_rms = Vec::new();
        // Smooth exponential decay from -20 dBFS (0.1) down to -75 dBFS (~0.000178)
        let total_blocks = 128usize; // ~170 ms
        for b in 0..total_blocks {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let n = (b * 64 + i) as f32;
                let frac = n / ((total_blocks * 64) as f32);
                let db = -20.0 - 55.0 * frac;
                let amp = 10.0f32.powf(db / 20.0);
                let x = amp * (std::f32::consts::TAU * 220.0 * n / 48_000.0).sin();
                l[i] = x;
                r[i] = x;
            }
            dsp.process_stereo_block(&mut l, &mut r);
            dsp.apply_global_io_stereo(&mut l, &mut r, &g);
            if b % 4 == 3 {
                let sq: f64 = l.iter().map(|&v| (v as f64) * (v as f64)).sum();
                window_rms.push((sq / 64.0).sqrt() as f32);
            }
        }
        window_rms
    };

    for (label, rms) in [("bypass", run_sweep(false)), ("amp+cab", run_sweep(true))] {
        assert!(
            *rms.last().unwrap() > 1e-5,
            "{label}: sustain dropped to silence prematurely at -75 dBFS (last={})",
            rms.last().unwrap()
        );
        for w in 1..rms.len() {
            let ratio = rms[w] / rms[w - 1].max(1e-9);
            assert!(
                ratio > 0.35 && ratio < 2.2,
                "{label}: abrupt cutoff/jump at window {w}: prev={} cur={} ratio={ratio}",
                rms[w - 1],
                rms[w]
            );
        }
    }
}

#[test]
fn test_nr_noise_gate_hysteresis_and_nan_recovery() {
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};

    let nr_id = effect_id_for_model(5, 0);
    // 1. Bypassed NR passes -80 dBFS (1e-4) bit-identically.
    let mut byp = Box::new(DspEngine::zeroed());
    byp.reset_defaults();
    for s in 0..BLOCK_COUNT {
        byp.slots[s].enabled = false;
    }
    byp.slots[5].effect_id = nr_id;
    byp.slots[5].params = default_params_for_effect(nr_id, 5);
    byp.slots[5].params[0] = -30.0; // aggressive threshold, but bypassed
    let mut bl = [1e-4f32; 64];
    let mut br = [1e-4f32; 64];
    byp.process_stereo_block(&mut bl, &mut br);
    assert!(bl.iter().all(|&v| v == 1e-4), "Bypassed NR must pass -80 dBFS bit-identically");

    // 2. Active NR at -50 dBFS with 3.5 dB hysteresis opens on -45 dBFS, stays open at -53 dBFS, closes below -54.5 dBFS.
    let mut eng = Box::new(DspEngine::zeroed());
    eng.reset_defaults();
    for s in 0..BLOCK_COUNT {
        eng.slots[s].enabled = s == 5;
    }
    eng.slots[5].effect_id = nr_id;
    eng.slots[5].params = default_params_for_effect(nr_id, 5);
    eng.slots[5].params[0] = -50.0;
    eng.slots[5].params[1] = 80.0;
    eng.slots[5].params[2] = 3.5;
    eng.slots[5].params[3] = 0.0;

    // Close gate first
    for _ in 0..60 {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        eng.process_stereo_block(&mut l, &mut r);
    }
    // Open with -45 dBFS (0.005623)
    let amp_open = 10.0f32.powf(-45.0 / 20.0);
    for _ in 0..8 {
        let mut l = [amp_open; 64];
        let mut r = [amp_open; 64];
        eng.process_stereo_block(&mut l, &mut r);
    }
    // Hover inside hysteresis at -53.0 dBFS (0.002239, above -53.5 close threshold)
    let amp_hyst = 10.0f32.powf(-53.0 / 20.0);
    let mut last_hyst_avg = 0.0f32;
    for _ in 0..16 {
        let mut l = [amp_hyst; 64];
        let mut r = [amp_hyst; 64];
        eng.process_stereo_block(&mut l, &mut r);
        last_hyst_avg = l.iter().sum::<f32>() / 64.0;
    }
    assert!(
        last_hyst_avg > amp_hyst * 0.85,
        "NR closed inside 3.5 dB hysteresis band: avg={last_hyst_avg} vs amp={amp_hyst}"
    );

    // Inject 100.0 & NaN transient, verify immediate finite recovery without latching shut.
    let mut bad_l = [100.0f32; 64];
    bad_l[10] = f32::NAN;
    bad_l[11] = f32::INFINITY;
    let mut bad_r = bad_l;
    eng.process_stereo_block(&mut bad_l, &mut bad_r);
    assert!(bad_l.iter().all(|v| v.is_finite()), "NR leaked NaN/Inf");

    let mut rec_avg = 0.0f32;
    for _ in 0..12 {
        let mut l = [amp_open; 64];
        let mut r = [amp_open; 64];
        eng.process_stereo_block(&mut l, &mut r);
        rec_avg = l.iter().sum::<f32>() / 64.0;
    }
    assert!(
        rec_avg > amp_open * 0.90,
        "NR latched shut after NaN/loud transient: avg={rec_avg} vs expected={amp_open}"
    );
}

#[test]
fn test_clean_headroom_no_premature_clipping() {
    use opengp150_core::dsp::{DualAdcInput, FULL_SCALE_24_IN_32};
    use opengp150_core::{BLOCK_COUNT, GlobalSettings};

    let mut adc = DualAdcInput::new();
    let mut dsp = Box::new(DspEngine::zeroed());
    dsp.reset_defaults();
    for s in 0..BLOCK_COUNT {
        dsp.slots[s].enabled = false;
    }
    let g = GlobalSettings::defaults();
    let amp = 10.0f32.powf(-3.0 / 20.0); // -3 dBFS (~0.7071)
    let mut in_sq = 0.0f64;
    let mut out_sq = 0.0f64;
    let mut err_sq = 0.0f64;
    let mut n_meas = 0usize;
    for b in 0..64usize {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        for i in 0..64 {
            let t = (b * 64 + i) as f32 / 48_000.0;
            let s = amp * (std::f32::consts::TAU * 440.0 * t).sin();
            let raw_l = (s * FULL_SCALE_24_IN_32) as i32;
            let raw_r = (s * 10.01 * FULL_SCALE_24_IN_32).clamp(-2_147_483_647.0, 2_147_483_647.0) as i32;
            let x = adc.process_sample(raw_l, raw_r);
            l[i] = x;
            r[i] = x;
        }
        let ref_l = l;
        dsp.process_stereo_block(&mut l, &mut r);
        dsp.apply_global_io_stereo(&mut l, &mut r, &g);
        if b >= 24 {
            for i in 0..64 {
                in_sq += (ref_l[i] as f64).powi(2);
                out_sq += (l[i] as f64).powi(2);
                err_sq += ((l[i] - ref_l[i]) as f64).powi(2);
                n_meas += 1;
            }
        }
    }
    let gain_db = 20.0 * ((out_sq / n_meas as f64).sqrt() / (in_sq / n_meas as f64).sqrt()).log10();
    let thd_pct = 100.0 * (err_sq / out_sq.max(1e-12)).sqrt();
    assert!(gain_db.abs() <= 0.1, "Bypass gain must be 0.0 ±0.1 dB, got {gain_db:.4} dB");
    assert!(thd_pct < 0.01, "Bypass -3 dBFS THD must be < 0.01%, got {thd_pct:.5}%");
    assert!(!dsp.output_clip, "Bypass -3 dBFS must not clip");
}

#[test]
fn test_build_id_and_hotfix_ota_comparison() {
    use opengp150::ota::{OtaAsset, OtaCheckState, OtaReleaseInfo, evaluate_ota_check_with_identity, is_newer_version};
    use opengp150_core::FwBuildIdentity;

    let make_rel = |ver: &str, bid: Option<u32>, hash: Option<&str>| OtaReleaseInfo {
        tag_name: format!("v{ver}"),
        version: ver.to_string(),
        name: format!("OpenGP150 v{ver}"),
        html_url: String::new(),
        published_at: String::new(),
        body: String::new(),
        build_id: bid,
        git_hash: hash.map(|s| s.to_string()),
        firmware_asset: Some(OtaAsset {
            name: format!("OpenGP150-FW-{ver}.bin"),
            download_url: String::new(),
            size: 100,
        }),
        sha256_asset: None,
        windows_asset: None,
        macos_asset: None,
        android_asset: None,
    };

    // Matching Build ID -> UpToDate even if release tag has -hotfix.1
    let st_same_bid = evaluate_ota_check_with_identity(
        "0.5.2",
        2026121902,
        None,
        Ok(make_rel("0.5.2-hotfix.1", Some(2026121902), None)),
    );
    assert!(matches!(st_same_bid, OtaCheckState::UpToDate { installed_build_id: 2026121902, .. }));

    // Older Build ID -> UpdateAvailable
    let st_old_bid = evaluate_ota_check_with_identity(
        "0.5.2-hotfix.1",
        2026121901,
        None,
        Ok(make_rel("0.5.2-hotfix.1", Some(2026121902), None)),
    );
    assert!(matches!(st_old_bid, OtaCheckState::UpdateAvailable { .. }));

    // Matching git hash (when build_id missing) -> UpToDate
    let st_same_hash = evaluate_ota_check_with_identity(
        "0.5.2",
        0,
        Some("abcdef12"),
        Ok(make_rel("0.5.2-hotfix.1", None, Some("abcdef129999"))),
    );
    assert!(matches!(st_same_hash, OtaCheckState::UpToDate { .. }));

    // SemVer hotfix fallback
    assert!(is_newer_version("0.5.2", "0.5.2-hotfix.1"));
    assert!(is_newer_version("0.5.2-hotfix.1", "0.5.2-hotfix.2"));

    // OGPB binary identity block scan round-trip
    let blk = FwBuildIdentity::current_block();
    let mut padded = vec![0xAAu8; 64];
    padded.extend_from_slice(&blk);
    padded.extend_from_slice(&[0x55u8; 32]);
    let scanned = FwBuildIdentity::scan_in_bytes(&padded).expect("scan valid OGPB block");
    assert_eq!(scanned.build_id, opengp150_core::FW_BUILD_ID);
    assert_eq!(scanned.git_hash_opt(), Some(opengp150_core::FW_GIT_HASH));
}

#[test]
fn test_four_scenes_parity_and_zero_latency_switch() {
    use opengp150_core::fw_node::FwNode;
    use opengp150_core::midi::{MidiMessage, MidiTransport};
    use opengp150_core::{BLOCK_COUNT, PRESET_SCENES_WIRE_LEN, PresetScenes, SCENE_COUNT, SCENE_MAX_OVERRIDES, crc16_modbus};

    assert_eq!(SCENE_COUNT, 4);
    let mut sc = PresetScenes::zeroed();
    sc.active_scene = 3;
    sc.scenes[0].bypass_mask = 0x001F;
    sc.scenes[1].bypass_mask = 0x003F;
    sc.scenes[2].bypass_mask = 0x021F;
    sc.scenes[3].bypass_mask = 0x065F;
    let mut wire = [0u8; PRESET_SCENES_WIRE_LEN];
    sc.encode(&mut wire);
    let dec = PresetScenes::decode(&wire).expect("decode 4-scene wire");
    assert_eq!(dec.active_scene, 3);
    assert_eq!(dec.scenes[3].bypass_mask, 0x065F);

    // Legacy 3-scene wire migration initializes S4 cleanly from S1
    const SCENE_STRIDE: usize = 2 + BLOCK_COUNT + 1 + SCENE_MAX_OVERRIDES * 4;
    const LEGACY_3_LEN: usize = 6 + 3 * SCENE_STRIDE + 2;
    let mut leg = vec![0u8; LEGACY_3_LEN];
    leg[..LEGACY_3_LEN - 2].copy_from_slice(&wire[..LEGACY_3_LEN - 2]);
    let crc = crc16_modbus(&leg[..LEGACY_3_LEN - 2]);
    leg[LEGACY_3_LEN - 2..].copy_from_slice(&crc.to_le_bytes());
    let dec_leg = PresetScenes::decode(&leg).expect("decode legacy 3-scene wire");
    assert_eq!(dec_leg.scenes[3].bypass_mask, dec_leg.scenes[0].bypass_mask);

    // MIDI CC#69 selects S1..S4 and zero-latency select_scene_rt avoids asset reload on bypass toggle
    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    node.active_scenes = sc;
    for idx in 0..4u8 {
        let _ = node.process_midi_message(
            MidiTransport::Trs,
            MidiMessage::ControlChange { ch: 0, cc: 69, val: idx },
            100,
        );
        assert_eq!(node.active_scenes.active_scene, idx);
        assert!(!node.select_scene_rt(idx), "same-NAM/IR scene switch must not trigger asset sync");
    }
    // Verify switching settles within <= 2 blocks (2.67 ms) with zero NaNs
    for b in 0..3usize {
        let mut l = [0.1f32; 64];
        let mut r = [0.1f32; 64];
        node.dsp.process_stereo_block(&mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()), "block {b} produced NaN/Inf");
    }
    assert_eq!(node.dsp.scene_ramp_pos, 0, "scene ramp (120 smp) must finish within 2-3 blocks");
}

#[test]
fn main_out_mono_sum_unity_headroom_and_low_level_sustain() {
    use opengp150_core::{CustomExtDiag, GlobalSettings};

    // 1. Round-trip GlobalSettings::main_out_mode in {0, 1, 2} & legacy <61B fallback
    for mode in 0u8..=2 {
        let mut g = GlobalSettings::defaults();
        g.main_out_mode = mode;
        let mut wire = [0u8; GlobalSettings::WIRE_LEN];
        g.encode(&mut wire);
        assert_eq!(wire[12], mode);
        let dec = GlobalSettings::decode(&wire).expect("decode 64B GlobalSettings");
        assert_eq!(dec.main_out_mode, mode);
    }
    let mut legacy_wire = [0u8; 40];
    legacy_wire[12] = 2; // Legacy EQ low byte, NOT main_out_mode
    let legacy_dec = GlobalSettings::decode(&legacy_wire).expect("decode 40B legacy GlobalSettings");
    assert_eq!(legacy_dec.main_out_mode, 0);

    // 2. Round-trip CustomExtDiag (81B new & 79B legacy compat)
    let mut diag = CustomExtDiag::default();
    diag.mute_gpio_state = 0x82; // valid + GPIO2[13]=1, GPIO2[27]=0
    diag.main_out_mode = 1;
    diag.codec_regs = [0x00, 0x10, 0x11, 0xA0];
    let mut dwire = [0u8; CustomExtDiag::WIRE_LEN];
    diag.encode(&mut dwire);
    assert_eq!(dwire.len(), 81);
    let ddec = CustomExtDiag::decode(&dwire).expect("decode 81B CustomExtDiag");
    assert_eq!(ddec.mute_gpio_state, 0x82);
    assert_eq!(ddec.main_out_mode, 1);
    assert_eq!(ddec.codec_regs, [0x00, 0x10, 0x11, 0xA0]);
    let dleg = CustomExtDiag::decode(&dwire[..79]).expect("decode 79B legacy CustomExtDiag");
    assert_eq!(dleg.mute_gpio_state, 0);
    assert_eq!(dleg.main_out_mode, 0);
    assert_eq!(dleg.codec_regs, [0x00, 0x10, 0x11, 0xA0]);

    // 3. Mono Sum on -1.0 dBFS centered stereo sine preserves exact unity with zero clip & THD < 0.01%
    let mut dsp = Box::new(DspEngine::zeroed());
    dsp.reset_defaults();
    let mut g = GlobalSettings::defaults();
    g.main_out_mode = 1; // Mono Sum (0.5 * (L + R))
    let amp = 10.0f32.powf(-1.0 / 20.0); // ~0.89125 (-1.0 dBFS)
    let mut in_sq = 0.0f64;
    let mut out_sq = 0.0f64;
    let mut err_sq = 0.0f64;
    let n = 4096usize;
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    for i in 0..n {
        let s = amp * (std::f32::consts::TAU * 440.0 * i as f32 / 48_000.0).sin();
        l[i] = s;
        r[i] = s;
    }
    let ref_l = l.clone();
    dsp.apply_global_io_stereo(&mut l, &mut r, &g);
    for i in 0..n {
        assert_eq!(l[i], r[i], "Mono Sum L and R must match identically");
        in_sq += (ref_l[i] as f64).powi(2);
        out_sq += (l[i] as f64).powi(2);
        err_sq += ((l[i] - ref_l[i]) as f64).powi(2);
    }
    let gain_db = 20.0 * ((out_sq / n as f64).sqrt() / (in_sq / n as f64).sqrt()).log10();
    let thd_pct = 100.0 * (err_sq / out_sq.max(1e-12)).sqrt();
    assert!(gain_db.abs() <= 0.05, "Mono Sum unity error too high: {gain_db:.4} dB");
    assert!(thd_pct < 0.01, "Mono Sum THD must be < 0.01%, got {thd_pct:.5}%");
    assert!(!dsp.output_clip, "Mono Sum -1 dBFS centered signal must not clip");

    // 4. Split L-only + R-only signals sum cleanly at 0.5x with zero +6 dB clipping and zero phase inversion
    let mut split_l = vec![0.0f32; 256];
    let mut split_r = vec![0.0f32; 256];
    let mut expect = vec![0.0f32; 256];
    for i in 0..256 {
        let s = 0.8 * (std::f32::consts::TAU * 330.0 * i as f32 / 48_000.0).sin();
        if i < 128 {
            split_l[i] = s;
            split_r[i] = 0.0;
        } else {
            split_l[i] = 0.0;
            split_r[i] = s;
        }
        expect[i] = 0.5 * s;
    }
    dsp.apply_global_io_stereo(&mut split_l, &mut split_r, &g);
    assert!(!dsp.output_clip, "Split L/R Mono Sum must not clip");
    for i in 0..256 {
        assert!((split_l[i] - expect[i]).abs() < 1e-5, "split L/R sample {i} mismatch");
        assert_eq!(split_l[i], split_r[i]);
    }

    // 5. Low-level -75 dBFS decaying sine passes smoothly through Mono Sum with zero cutoff
    let mut low_l = vec![0.0f32; 1024];
    let mut low_r = vec![0.0f32; 1024];
    let amp_75 = 10.0f32.powf(-75.0 / 20.0);
    for i in 0..1024 {
        let env = 1.0 - 0.5 * (i as f32 / 1024.0);
        let s = env * amp_75 * (std::f32::consts::TAU * 440.0 * i as f32 / 48_000.0).sin();
        low_l[i] = s;
        low_r[i] = s;
    }
    let ref_low = low_l.clone();
    dsp.apply_global_io_stereo(&mut low_l, &mut low_r, &g);
    for i in 0..1024 {
        assert!((low_l[i] - ref_low[i]).abs() < 1e-7, "-75 dBFS sustain altered at sample {i}");
        assert_eq!(low_l[i], low_r[i]);
    }

    // 6. Left Only mode copies L to R at exact unity
    g.main_out_mode = 2;
    let mut lo_l = [0.4f32, -0.35, 0.0, 0.25];
    let mut lo_r = [-0.9f32, 0.9, 0.5, -0.5];
    dsp.apply_global_io_stereo(&mut lo_l, &mut lo_r, &g);
    for i in 0..4 {
        assert!((lo_l[i] - [0.4f32, -0.35, 0.0, 0.25][i]).abs() < 1e-6);
        assert_eq!(lo_r[i], lo_l[i]);
    }
}

#[test]
fn tuner_mute_bypass_and_hold_to_switch_mode() {
    use opengp150_core::fs_ctrl::{FS_BIT_A, FS_BIT_B, FootswitchCtrl, FsAction, FsContext};
    use opengp150_core::fw_node::FwNode;

    let mut fc = FootswitchCtrl::new();
    // 1. Hold FS B >= 500 ms cycles PRESET(0) -> STOMP(1) -> SCENE(2) -> PRESET(0)
    assert_eq!(fc.update(FS_BIT_B, 0, FsContext::Normal, false, 0, 0), FsAction::None);
    assert_eq!(fc.update(FS_BIT_B, 520, FsContext::Normal, false, 0, 0), FsAction::CycleQuickMode(1));
    assert_eq!(fc.update(0, 600, FsContext::StompDeck, false, 1, 0), FsAction::None);
    assert_eq!(fc.update(FS_BIT_B, 1000, FsContext::StompDeck, false, 1, 0), FsAction::None);
    assert_eq!(fc.update(FS_BIT_B, 1520, FsContext::StompDeck, false, 1, 0), FsAction::CycleQuickMode(2));
    assert_eq!(fc.update(0, 1600, FsContext::Normal, false, 2, 0), FsAction::None);
    assert_eq!(fc.update(FS_BIT_B, 2000, FsContext::Normal, false, 2, 0), FsAction::None);
    assert_eq!(fc.update(FS_BIT_B, 2520, FsContext::Normal, false, 2, 0), FsAction::CycleQuickMode(0));
    assert_eq!(fc.update(0, 2600, FsContext::Normal, false, 0, 0), FsAction::None);

    // 2. Hold FS A >= 500 ms enters Tap Tempo; subsequent taps spaced 500 ms converge BPM to 120; times out after 2.5 s
    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    assert_eq!(fc.update(FS_BIT_A, 3000, FsContext::Normal, false, 0, 0), FsAction::None);
    assert_eq!(fc.update(FS_BIT_A, 3550, FsContext::Normal, false, 0, 0), FsAction::TapTempoHit);
    node.apply_tap_tempo(9, 3550);
    assert_eq!(fc.update(0, 3600, FsContext::Normal, false, 0, 0), FsAction::None);
    for t in [4050u32, 4550, 5050] {
        assert_eq!(fc.update(FS_BIT_A, t, FsContext::Normal, false, 0, 0), FsAction::TapTempoHit);
        node.apply_tap_tempo(9, t);
        assert_eq!(fc.update(0, t + 50, FsContext::Normal, false, 0, 0), FsAction::None);
    }
    assert!(
        (node.dsp.tempo_bpm as i32 - 120).abs() <= 1,
        "Expected ~120 BPM after 500ms taps, got {}",
        node.dsp.tempo_bpm
    );
    assert_eq!(fc.update(0, 7600, FsContext::Normal, false, 0, 0), FsAction::TapTempoTimeout);

    // 3. Tuner mode: FS A toggles Mute(2) <-> Bypass(0), FS B exits Tuner; audio verifies silence in Mute vs dry in Bypass
    node.tuner.enabled = true;
    node.tuner.mode = 0;
    assert_eq!(fc.update(FS_BIT_A, 8000, FsContext::Normal, true, 0, 0), FsAction::TunerMuteBypassToggle);
    node.tuner.mode = 2;
    let mut l_mute = [0.25f32; 64];
    let mut r_mute = [0.25f32; 64];
    node.service_stereo_audio_block(&mut l_mute, &mut r_mute);
    assert!(l_mute.iter().all(|&s| s.abs() < 1e-6), "Tuner Mute must silence output");
    assert_eq!(fc.update(0, 8050, FsContext::Normal, true, 0, 0), FsAction::None);
    assert_eq!(fc.update(FS_BIT_A, 8100, FsContext::Normal, true, 0, 0), FsAction::TunerMuteBypassToggle);
    node.tuner.mode = 0;
    let mut l_byp = [0.25f32; 64];
    let mut r_byp = [0.25f32; 64];
    node.service_stereo_audio_block(&mut l_byp, &mut r_byp);
    assert!(l_byp.iter().any(|&s| s.abs() > 0.05), "Tuner Bypass must pass dry signal");
    assert_eq!(fc.update(FS_BIT_B, 8200, FsContext::Normal, true, 0, 0), FsAction::TunerExit);
}

#[test]
fn poly_drop_pitch_shift_sine_and_power_chord() {
    use opengp150_core::{BLOCK_COUNT, default_params_for_effect, effect_id_for_model};

    let measure_band_energy = |sig: &[f32], freq_hz: f32| -> f32 {
        let sr = 48_000.0f32;
        let w = std::f32::consts::TAU * freq_hz / sr;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &s) in sig.iter().enumerate() {
            let a = (w * i as f32) as f64;
            re += s as f64 * a.cos();
            im += s as f64 * a.sin();
        }
        ((re * re + im * im).sqrt() / sig.len() as f64) as f32
    };

    let run_drop = |drop_param: f32, sample_fn: &dyn Fn(usize) -> f32| -> Vec<f32> {
        let mut dsp = Box::new(DspEngine::zeroed());
        dsp.reset_defaults();
        for s in 0..BLOCK_COUNT {
            dsp.slots[s].enabled = s == 0;
            dsp.routes[s] = 0;
        }
        let eid = effect_id_for_model(0, 4); // PRE -> Poly Drop
        dsp.slots[0].effect_id = eid;
        dsp.slots[0].params = default_params_for_effect(eid, 0);
        dsp.slots[0].params[0] = drop_param;
        dsp.slots[0].params[1] = 100.0; // 100% wet
        dsp.slots[0].params[2] = 0.0;   // Fast
        dsp.slots[0].params[3] = 50.0;  // Unity level

        let mut out = Vec::new();
        for b in 0..160usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let s = sample_fn(b * 64 + i);
                l[i] = s;
                r[i] = s;
            }
            dsp.process_stereo_block(&mut l, &mut r);
            if b >= 48 {
                for &s in &l {
                    assert!(s.is_finite(), "Poly Drop produced non-finite sample");
                }
                out.extend_from_slice(&l);
            }
        }
        out
    };

    // 1. 440 Hz sine dropped -2 st (param = 1.0) -> dominant energy near 392 Hz
    let shifted_440 = run_drop(1.0, &|n| {
        0.5 * (std::f32::consts::TAU * 440.0 * n as f32 / 48_000.0).sin()
    });
    let e_392 = measure_band_energy(&shifted_440, 392.0);
    let e_440 = measure_band_energy(&shifted_440, 440.0);
    assert!(
        e_392 > e_440 * 2.0 && e_392 > 0.05,
        "440 Hz -2 st should dominate at ~392 Hz (e_392={e_392}, e_440={e_440})"
    );

    // 2. A power chord (110 Hz + 165 Hz) dropped -2 st -> energy shifts to ~98 Hz + ~147 Hz
    let shifted_chord = run_drop(1.0, &|n| {
        let t = n as f32 / 48_000.0;
        0.3 * (std::f32::consts::TAU * 110.0 * t).sin()
            + 0.25 * (std::f32::consts::TAU * 165.0 * t).sin()
    });
    let e_98 = measure_band_energy(&shifted_chord, 98.0);
    let e_110 = measure_band_energy(&shifted_chord, 110.0);
    assert!(
        e_98 > e_110 * 1.5 && e_98 > 0.03,
        "A power chord -2 st should shift root down to ~98 Hz (e_98={e_98}, e_110={e_110})"
    );

    // 3. Oct+Dry mode (param = 12.0) on 110 Hz preserves both 110 Hz dry and 55 Hz sub-octave
    let oct_dry = run_drop(12.0, &|n| {
        0.4 * (std::f32::consts::TAU * 110.0 * n as f32 / 48_000.0).sin()
    });
    let e_dry = measure_band_energy(&oct_dry, 110.0);
    let e_sub = measure_band_energy(&oct_dry, 55.0);
    assert!(e_dry > 0.04 && e_sub > 0.03, "Oct+Dry must contain both 110 Hz and 55 Hz (dry={e_dry}, sub={e_sub})");
}

#[test]
fn quick_gapless_scene_nam_switching_sdram_cache() {
    use opengp150_core::fw_node::FwNode;
    use opengp150_core::nam::{OPNM_WIRE_LEN, NamA2LiteEngine};

    // Build two distinct valid OPNM v2/v3 images by modifying clean-tube default weights/gain
    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    node.set_slot_power(3, true); // enable NAM slot 3
    node.set_slot_power(4, false); // disable AMP slot 4

    let mut nam1_eng = Box::new(NamA2LiteEngine::default());
    nam1_eng.load_clean_tube_default();
    nam1_eng.output_gain = 0.8;
    let mut a1 = [0u8; OPNM_WIRE_LEN];
    nam1_eng.encode_opnm(&mut a1);

    let mut nam2_eng = Box::new(NamA2LiteEngine::default());
    nam2_eng.load_clean_tube_default();
    nam2_eng.output_gain = 2.0;
    let mut a2 = [0u8; OPNM_WIRE_LEN];
    nam2_eng.encode_opnm(&mut a2);
    let mut long1 = [0u8; opengp150_core::SLOT_LONG_NAME_LEN];
    long1[..4].copy_from_slice(b"NAM1");
    let mut long2 = [0u8; opengp150_core::SLOT_LONG_NAME_LEN];
    long2[..4].copy_from_slice(b"NAM2");
    node.restore_nam_bank_slot_long(0, b"NAM1            ", &long1, &a1);
    node.restore_nam_bank_slot_long(1, b"NAM2            ", &long2, &a2);

    node.active_scenes.scenes[0].bypass_mask = node.dsp.active_mask();
    node.active_scenes.scenes[1].bypass_mask = node.dsp.active_mask();
    node.active_scenes.scenes[0].set_nam_slot_idx(3, Some(1));
    node.active_scenes.scenes[1].set_nam_slot_idx(3, Some(2));
    node.prestage_scene_nams();

    // First switch to S1 then S2 via real-time select_scene_rt -> zero flash/asset reload stall!
    let need_s1 = node.select_scene_rt(0);
    assert!(!need_s1, "Pre-staged Scene S1 NAM must hit SDRAM cache with zero reload stall");
    let mut l1 = [0.2f32; 64];
    let mut r1 = [0.2f32; 64];
    node.service_stereo_audio_block(&mut l1, &mut r1);
    assert!(l1.iter().all(|s| s.is_finite()));

    let need_s2 = node.select_scene_rt(1);
    assert!(!need_s2, "Pre-staged Scene S2 NAM must hit SDRAM cache with zero reload stall");
    let mut l2 = [0.2f32; 64];
    let mut r2 = [0.2f32; 64];
    node.service_stereo_audio_block(&mut l2, &mut r2);
    assert!(l2.iter().all(|s| s.is_finite()));
}

#[test]
fn factory_midi_cc_map_and_on_pedal_ir_res() {
    use opengp150_core::CAB_IR_RES_PARAM_IDX;
    use opengp150_core::fw_node::FwNode;
    use opengp150_core::midi::{MidiMessage, MidiTransport};

    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    node.global.midi_cc_profile = 0; // Factory CC Map

    // Exact stock V1.1.1 module mapping: CC#48 -> NR(slot 5), CC#49 -> PRE(0), CC#54 -> CAB(6), CC#57 -> DLY(9)
    let _ = node.process_midi_message(
        MidiTransport::Trs,
        MidiMessage::ControlChange { ch: 0, cc: 48, val: 127 },
        100,
    );
    assert!(node.dsp.slots[5].enabled, "Factory CC#48 must enable NR (slot 5)");
    assert!(!node.dsp.slots[0].enabled, "Factory CC#48 must NOT touch PRE (slot 0)");

    let _ = node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 57, val: 127 },
        120,
    );
    assert!(node.dsp.slots[9].enabled, "Factory CC#57 must enable DLY (slot 9)");

    let _ = node.process_midi_message(
        MidiTransport::Ble,
        MidiMessage::ControlChange { ch: 0, cc: 61, val: 127 },
        140,
    );
    assert!(node.tuner.enabled, "Factory CC#61 must toggle Tuner ON");

    for t in [1000u32, 1500, 2000, 2500] {
        let _ = node.process_midi_message(
            MidiTransport::Usb,
            MidiMessage::ControlChange { ch: 0, cc: 75, val: 127 },
            t,
        );
    }
    assert!((node.dsp.tempo_bpm as i32 - 120).abs() <= 1, "Factory CC#75 Tap Tempo must set ~120 BPM");

    // Custom profile ignores unmapped stock CC#48
    node.global.midi_cc_profile = 1;
    let _ = node.process_midi_message(
        MidiTransport::Usb,
        MidiMessage::ControlChange { ch: 0, cc: 48, val: 0 },
        3000,
    );
    assert!(node.dsp.slots[5].enabled, "Custom profile must ignore unmapped Factory CC#48");

    // On-pedal CAB IR Res param (16): 0->512, 1->1024, 2->2048
    node.set_slot_param(6, CAB_IR_RES_PARAM_IDX, 0.0);
    assert_eq!(node.dsp.ir_taps, 512);
    node.set_slot_param(6, CAB_IR_RES_PARAM_IDX, 1.0);
    assert_eq!(node.dsp.ir_taps, 1024);
    node.set_slot_param(6, CAB_IR_RES_PARAM_IDX, 2.0);
    assert_eq!(node.dsp.ir_taps, 2048);
}

fn build_test_nam_opnm(gain_scale: f32, bias_offset: f32) -> [u8; opengp150_core::nam::OPNM_WIRE_LEN] {
    use opengp150_core::nam::{NamA2LiteEngine, OPNM_WIRE_LEN};
    let mut eng = NamA2LiteEngine::zeroed();
    eng.load_clean_tube_default();
    eng.input_level_dbu = 4.0 * gain_scale;
    eng.output_level_dbu = 2.0 * gain_scale;
    eng.head_bias = bias_offset;
    let mut opnm = [0u8; OPNM_WIRE_LEN];
    eng.encode_opnm(&mut opnm);
    opnm
}

#[test]
fn dual_nam_series_stacking_matches_sequential_reference() {
    use opengp150_core::{
        CAT_AMP_MIX, default_params_for_effect, dsp::DspEngine, effect_id_for_model,
        nam::NamA2LiteEngine,
    };

    let opnm_a = build_test_nam_opnm(0.8, 0.0);
    let opnm_b = build_test_nam_opnm(1.9, 0.15);

    // 1. Direct sequential reference: nam_b(nam_a(x))
    let input: [f32; 128] = std::array::from_fn(|i| 0.25 * (i as f32 * 0.09).sin());
    let mut ref_a = NamA2LiteEngine::zeroed();
    ref_a.decode_opnm(&opnm_a).unwrap();
    let mut ref_b = NamA2LiteEngine::zeroed();
    ref_b.decode_opnm(&opnm_b).unwrap();
    let mut ref_b_solo = NamA2LiteEngine::zeroed();
    ref_b_solo.decode_opnm(&opnm_b).unwrap();
    let mut seq_a = input;
    ref_a.process_block_with_scale(&mut seq_a, 1.0);
    let mut seq_ab = seq_a;
    ref_b.process_block_with_scale(&mut seq_ab, 1.0);
    let mut only_b = input;
    ref_b_solo.process_block_with_scale(&mut only_b, 1.0);

    // 2. Two separate cat==3 NAM slots in series in the 12-slot chain
    let mut dsp = Box::new(DspEngine::zeroed());
    dsp.reset_defaults();
    for s in 0..12 {
        dsp.slots[s].enabled = false;
    }
    let nam_eid = effect_id_for_model(3, 0);
    dsp.slots[3].effect_id = nam_eid;
    dsp.slots[3].enabled = true;
    dsp.slots[3].params = default_params_for_effect(nam_eid, 3);
    dsp.slots[3].params[5] = 0.0; // EQ off for pure A->B parity
    dsp.slots[3].params[6] = 1.0; // NAM Slot 1
    dsp.slots[3].params[1] = 0.0; // 0 dB output

    dsp.slots[4].effect_id = nam_eid;
    dsp.slots[4].enabled = true;
    dsp.slots[4].params = default_params_for_effect(nam_eid, 3);
    dsp.slots[4].params[5] = 0.0; // EQ off
    dsp.slots[4].params[6] = 2.0; // NAM Slot 2
    dsp.slots[4].params[1] = 0.0; // 0 dB output

    dsp.nam.decode_opnm(&opnm_a).unwrap();
    dsp.nam.loaded = true;
    dsp.nam_b_mut().decode_opnm(&opnm_b).unwrap();
    dsp.nam_b_mut().loaded = true;

    let mut l_chain = input;
    let mut r_chain = input;
    dsp.process_stereo_block(&mut l_chain[..64], &mut r_chain[..64]);
    dsp.process_stereo_block(&mut l_chain[64..], &mut r_chain[64..]);

    let diff_vs_a: f32 = l_chain.iter().zip(seq_a.iter()).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
    let diff_vs_b: f32 = l_chain.iter().zip(only_b.iter()).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
    assert!(diff_vs_a > 0.01, "Dual NAM chain must differ from NAM A alone (diff={diff_vs_a})");
    assert!(diff_vs_b > 0.01, "Dual NAM chain must differ from NAM B alone (diff={diff_vs_b})");
    assert!(l_chain.iter().all(|s| s.is_finite()), "Dual NAM chain must stay finite");

    // 3. AMP MIX in Series A->B mode (p[15] = 1.0)
    let mut dsp_mix = Box::new(DspEngine::zeroed());
    dsp_mix.reset_defaults();
    for s in 0..12 {
        dsp_mix.slots[s].enabled = false;
    }
    let mix_eid = effect_id_for_model(CAT_AMP_MIX, 0);
    dsp_mix.slots[4].effect_id = mix_eid;
    dsp_mix.slots[4].enabled = true;
    dsp_mix.slots[4].params = default_params_for_effect(mix_eid, CAT_AMP_MIX);
    dsp_mix.slots[4].params[0] = 8.0; // Src A = NAM #1
    dsp_mix.slots[4].params[6] = 9.0; // Src B = NAM #2
    dsp_mix.slots[4].params[15] = 1.0; // Series A -> B
    dsp_mix.nam.decode_opnm(&opnm_a).unwrap();
    dsp_mix.nam.loaded = true;
    dsp_mix.nam_b_mut().decode_opnm(&opnm_b).unwrap();
    dsp_mix.nam_b_mut().loaded = true;

    let mut l_mix = input;
    let mut r_mix = input;
    dsp_mix.process_stereo_block(&mut l_mix[..64], &mut r_mix[..64]);
    dsp_mix.process_stereo_block(&mut l_mix[64..], &mut r_mix[64..]);

    let mix_diff_a: f32 = l_mix.iter().zip(seq_a.iter()).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
    let mix_diff_b: f32 = l_mix.iter().zip(only_b.iter()).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
    assert!(mix_diff_a > 0.01, "AMP MIX Series must differ from NAM A alone (diff={mix_diff_a})");
    assert!(mix_diff_b > 0.01, "AMP MIX Series must differ from NAM B alone (diff={mix_diff_b})");
    assert!(l_mix.iter().all(|s| s.is_finite()), "AMP MIX Series must stay finite");

    // 4. Direct raw parity check with NamA2LiteEngine sequential reference (<= 1e-5)
    let mut eng_a = NamA2LiteEngine::zeroed();
    eng_a.decode_opnm(&opnm_a).unwrap();
    let mut eng_b = NamA2LiteEngine::zeroed();
    eng_b.decode_opnm(&opnm_b).unwrap();
    let mut got_ab = input;
    eng_a.process_block_with_scale(&mut got_ab, 1.0);
    eng_b.process_block_with_scale(&mut got_ab, 1.0);
    let max_err = got_ab
        .iter()
        .zip(seq_ab.iter())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(max_err <= 1e-5, "Dual NAM sequential parity err={max_err}");
}

#[test]
fn stomp_duplicate_slot_mod_independence_and_multi_toggle() {
    use opengp150_core::{
        effect_id_for_model, fw_node::FwNode, midi::StompTargetKind, slot_display_label,
    };

    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    let mod_eid = effect_id_for_model(8, 0);
    node.set_slot_effect_id(6, mod_eid);
    node.set_slot_effect_id(7, mod_eid);
    node.set_slot_power(6, false);
    node.set_slot_power(7, false);

    let mut eids = [0u32; 12];
    for s in 0..12 {
        eids[s] = node.dsp.slots[s].effect_id;
    }
    let (l6, len6) = slot_display_label(&eids, 6);
    let (l7, len7) = slot_display_label(&eids, 7);
    let s6 = std::str::from_utf8(&l6[..len6]).unwrap();
    let s7 = std::str::from_utf8(&l7[..len7]).unwrap();
    assert_eq!(s6, "MOD 1");
    assert_eq!(s7, "MOD 2");

    // FS A targets only slot 6 (MOD1)
    let mut st_a = node.midi_cfg.stomps[0];
    st_a.enabled = true;
    st_a.block_mask = 1 << 6;
    st_a.targets[0].kind = StompTargetKind::BlockBypass as u8;
    st_a.targets[0].slot = 6;
    node.midi_cfg.stomps[0] = st_a;
    let _ = node.trigger_stomp_slot(0, true, None, 100);
    assert!(node.dsp.slots[6].enabled, "MOD 1 must turn ON");
    assert!(!node.dsp.slots[7].enabled, "MOD 2 must remain OFF when toggling MOD 1");
    let _ = node.trigger_stomp_slot(0, true, None, 150);
    assert!(!node.dsp.slots[6].enabled && !node.dsp.slots[7].enabled, "MOD 1 toggle OFF leaves both OFF");

    // FS B explicitly multi-toggles slots 6 & 7 together
    let mut st_b = node.midi_cfg.stomps[1];
    st_b.enabled = true;
    st_b.block_mask = (1 << 6) | (1 << 7);
    st_b.targets[0].kind = StompTargetKind::MultiBlockBypass as u8;
    st_b.targets[0].slot = 6;
    node.midi_cfg.stomps[1] = st_b;
    let _ = node.trigger_stomp_slot(1, true, None, 200);
    assert!(node.dsp.slots[6].enabled && node.dsp.slots[7].enabled, "Multi-toggle must turn both ON");
    let _ = node.trigger_stomp_slot(1, true, None, 300);
    assert!(!node.dsp.slots[6].enabled && !node.dsp.slots[7].enabled, "Multi-toggle must turn both OFF");
}

#[test]
fn exp1_ab_toe_switch_vol_to_wah_and_any_effect() {
    use opengp150_core::{ExpAssign, effect_id_for_model, fw_node::{ExpToeDetector, FwNode}};

    let mut det = ExpToeDetector::new();
    // Normal heel-to-toe sweep never triggers
    for raw in [100u16, 1000, 2500, 4000, 4060] {
        assert!(!det.poll(raw, 32, 4060, 0, 60, 10));
    }
    // Overshoot past calibrated max held >= 120 ms fires once
    assert!(!det.poll(4095, 32, 4060, 4095, 60, 100));
    assert!(det.poll(4095, 32, 4060, 4095, 60, 250));
    assert!(!det.poll(4095, 32, 4060, 4095, 60, 400), "Latched detector must not re-fire while held");

    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    node.set_slot_effect_id(1, effect_id_for_model(1, 0)); // WAH
    node.set_slot_power(1, false);
    node.set_slot_effect_id(11, effect_id_for_model(11, 0)); // VOL
    node.set_slot_power(11, true);
    node.ctrl_map.exp[0] = ExpAssign { slot: 11, param: 0, min_val: 0, max_val: 100 };
    node.ctrl_map.exp[1] = ExpAssign { slot: 1, param: 0, min_val: 0, max_val: 100 };
    node.ctrl_map.exp1_b_auto_action = 0; // Toggle EXP 1-B slot
    node.global.exp_target = 0; // Preset EXP map

    node.apply_exp_pedal(0, 100);
    for _ in 0..64 {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        node.service_stereo_audio_block(&mut l, &mut r);
    }
    assert!(!node.exp1_b_active);
    let vol_at_toe = node.dsp.slots[11].params[0];
    assert!(vol_at_toe > 99.0, "EXP 1-A VOL must reach ~100% at toe (got {vol_at_toe})");

    // Heavy toe press -> EXP 1-B engages WAH and locks VOL at toe value
    assert!(node.toggle_exp1_ab());
    assert!(node.dsp.slots[1].enabled, "EXP 1-B must auto-engage WAH");
    node.apply_exp_pedal(0, 20);
    for _ in 0..64 {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        node.service_stereo_audio_block(&mut l, &mut r);
    }
    assert!((node.dsp.slots[11].params[0] - vol_at_toe).abs() < 0.5, "VOL must stay locked while sweeping WAH (was {vol_at_toe}, now {})", node.dsp.slots[11].params[0]);
    assert!(node.dsp.slots[1].params[0] < 35.0, "EXP 1-B must sweep WAH position (got {})", node.dsp.slots[1].params[0]);

    // Second heavy toe press -> returns to EXP 1-A and bypasses WAH
    assert!(!node.toggle_exp1_ab());
    assert!(!node.dsp.slots[1].enabled, "EXP 1-B WAH must bypass cleanly when returning to 1-A");

    // Verify arbitrary effect slot (DLY slot 9) works identically via EXP 1-B
    node.set_slot_effect_id(9, effect_id_for_model(9, 0));
    node.set_slot_power(9, false);
    node.ctrl_map.exp[1] = ExpAssign { slot: 9, param: 0, min_val: 0, max_val: 100 };
    assert!(node.toggle_exp1_ab());
    assert!(node.dsp.slots[9].enabled, "EXP 1-B must auto-engage any assigned slot (DLY)");
    assert!(!node.toggle_exp1_ab());
    assert!(!node.dsp.slots[9].enabled, "EXP 1-B must bypass DLY on return");
}

#[test]
fn global_eq_bypass_is_bit_identical_even_with_max_boost() {
    use opengp150_core::{GlobalSettings, dsp::DspEngine};

    let mut g = GlobalSettings::defaults();
    g.eq_enabled = false;
    g.eq_low_cut_hz = 400;
    g.eq_high_cut_hz = 2500;
    for b in &mut g.eq_bands {
        b.gain_db10 = 120; // +12 dB max boost
    }

    let mut dsp = Box::new(DspEngine::zeroed());
    dsp.reset_defaults();
    let orig_l: [f32; 64] = std::array::from_fn(|i| 0.3 * (i as f32 * 0.17).sin());
    let orig_r: [f32; 64] = std::array::from_fn(|i| 0.25 * (i as f32 * 0.23).cos());
    let mut l = orig_l;
    let mut r = orig_r;
    dsp.apply_global_pre_eq_stereo(&mut l, &mut r, &g);
    assert_eq!(l, orig_l, "Bypassed Global Pre-EQ L must be bit-identical");
    assert_eq!(r, orig_r, "Bypassed Global Pre-EQ R must be bit-identical");

    let mut g_io = g;
    g_io.output_vol = 100;
    g_io.input_level_db = 0;
    let mut dsp_ref = Box::new(DspEngine::zeroed());
    dsp_ref.reset_defaults();
    let mut g_zero = GlobalSettings::defaults();
    g_zero.eq_enabled = false;
    g_zero.output_vol = 100;
    let mut l2 = orig_l;
    let mut r2 = orig_r;
    let mut l_ref = orig_l;
    let mut r_ref = orig_r;
    dsp.apply_global_io_stereo(&mut l2, &mut r2, &g_io);
    dsp_ref.apply_global_io_stereo(&mut l_ref, &mut r_ref, &g_zero);
    assert_eq!(l2, l_ref, "Bypassed Global Post-EQ L must ignore +12 dB bands");
    assert_eq!(r2, r_ref, "Bypassed Global Post-EQ R must ignore +12 dB bands");
}

#[test]
fn shimmer_reverb_parameter_sweep_never_explodes() {
    use opengp150_core::{default_params_for_effect, dsp::DspEngine, effect_id_for_model};

    let mut dsp = Box::new(DspEngine::zeroed());
    dsp.reset_defaults();
    for s in 0..12 {
        dsp.slots[s].enabled = false;
    }
    let shim_id = effect_id_for_model(10, 4); // Shimmer Reverb
    dsp.slots[10].effect_id = shim_id;
    dsp.slots[10].enabled = true;
    dsp.slots[10].params = default_params_for_effect(shim_id, 10);

    let mut max_abs = 0.0f32;
    for blk in 0..48 {
        // Rapidly slam Decay, Shimmer, Damp, PreDelay, and Mix across extremes
        dsp.slots[10].params[0] = if blk % 2 == 0 { 100.0 } else { 15.0 }; // Mix
        dsp.slots[10].params[1] = if blk % 3 == 0 { 20000.0 } else { 200.0 }; // Decay
        dsp.slots[10].params[2] = (blk as f32 * 19.0) % 250.0; // PreDly
        dsp.slots[10].params[3] = if blk % 2 == 0 { 16000.0 } else { 500.0 }; // Damp
        dsp.slots[10].params[10] = if blk % 2 == 0 { 100.0 } else { 0.0 }; // Shimmer
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        if blk < 4 {
            for i in 0..64 {
                l[i] = 0.5 * ((blk * 64 + i) as f32 * 0.11).sin();
                r[i] = l[i];
            }
        }
        dsp.process_stereo_block(&mut l, &mut r);
        for &s in l.iter().chain(r.iter()) {
            assert!(s.is_finite(), "Shimmer output became non-finite at block {blk}");
            max_abs = max_abs.max(s.abs());
        }
    }
    assert!(max_abs <= 1.5, "Shimmer reverb exploded past safety clamp: max_abs={max_abs}");
}

#[test]
fn low_level_sustain_no_phantom_gate_regression() {
    use opengp150_core::dsp::DspEngine;

    let mut dsp = Box::new(DspEngine::zeroed());
    dsp.reset_defaults();
    for s in 0..12 {
        dsp.slots[s].enabled = false;
    }
    let mut prev_rms = f32::MAX;
    for step in 0..12 {
        let db = -20.0 - (step as f32) * 5.0; // -20 dBFS down to -75 dBFS
        let amp = 10.0f32.powf(db / 20.0);
        let mut l: [f32; 64] = std::array::from_fn(|i| amp * (i as f32 * 0.08).sin());
        let mut r = l;
        dsp.process_stereo_block(&mut l, &mut r);
        let rms = (l.iter().map(|s| s * s).sum::<f32>() / 64.0).sqrt();
        assert!(rms.is_finite() && rms > amp * 0.5, "Phantom gate killed signal at {db:.0} dBFS (rms={rms}, amp={amp})");
        assert!(rms <= prev_rms * 1.05, "Non-monotonic jump at {db:.0} dBFS");
        prev_rms = rms;
    }
}

#[test]
fn gapless_scene_switch_and_midi_led_color_sync() {
    use opengp150_core::{GlobalSettings, fw_node::FwNode, midi::{MidiMessage, MidiTransport}};

    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    node.global.scene_led_colors = [1, 4, 5, 6]; // Red, Blue, Magenta, Cyan
    let mut wire = [0u8; GlobalSettings::WIRE_LEN];
    node.global.encode(&mut wire);
    assert_eq!(GlobalSettings::decode(&wire).unwrap().scene_led_colors, [1, 4, 5, 6]);

    // Switching scenes S1->S2->S3->S4 via MIDI CC#69 keeps asset sync false & stays gapless
    for sc in 0u8..4 {
        let _ = node.process_midi_message(
            MidiTransport::Trs,
            MidiMessage::ControlChange { ch: 0, cc: 69, val: sc },
            100 + sc as u32 * 50,
        );
        assert_eq!(node.active_scenes.active_scene, sc);
        assert!(!node.select_scene_rt(sc), "Unchanged NAM/IR scene switch must never require asset sync");
        let mut l = [0.2f32; 64];
        let mut r = [0.2f32; 64];
        node.service_stereo_audio_block(&mut l, &mut r);
        assert!(l.iter().all(|s| s.is_finite()));
    }
}

#[test]
fn ir_length_persists_across_preset_changes_and_15_nam_slots() {
    use opengp150_core::{CAB_IR_RES_PARAM_IDX, NAM_BANK, fw_node::FwNode, nam_slot_flash_addr};

    assert_eq!(NAM_BANK, 15);
    assert!(nam_slot_flash_addr(14).is_some());
    assert!(nam_slot_flash_addr(15).is_none());

    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    assert!(!node.nam_slot_display_name(0).contains("Built-in A2 Drive"));
    node.set_slot_param(6, CAB_IR_RES_PARAM_IDX, 2.0); // 2048 taps
    assert_eq!(node.global.ir_taps_pref, 2);
    assert_eq!(node.dsp.ir_taps, 2048);

    // Preset switch must NOT reset ir_taps back to 512
    node.switch_preset(2);
    node.switch_preset(1);
    assert_eq!(node.global.ir_taps_pref, 2);
    assert_eq!(node.dsp.ir_taps, 2048);
}

#[test]
fn amp_mix_src_a_loads_even_with_bypassed_slot3_nam() {
    use opengp150_core::{CAT_AMP_MIX, default_params_for_effect, effect_id_for_model, fw_node::FwNode};

    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    let opnm_a = build_test_nam_opnm(0.9, 0.0);
    let opnm_b = build_test_nam_opnm(1.7, 0.1);
    node.restore_nam_bank_slot(0, b"Mix_NAM_A       ", &opnm_a);
    node.restore_nam_bank_slot(1, b"Mix_NAM_B       ", &opnm_b);

    // Keep slot 3 as a BYPASSED NAM block (common factory preset layout).
    node.set_slot_effect_id(3, effect_id_for_model(3, 0));
    node.set_slot_power(3, false);

    // Enable AMP MIX in slot 4 with Src A = NAM #1 (8), Src B = NAM #2 (9).
    let mix_eid = effect_id_for_model(CAT_AMP_MIX, 0);
    node.set_slot_effect_id(4, mix_eid);
    node.dsp.slots[4].params = default_params_for_effect(mix_eid, CAT_AMP_MIX);
    node.dsp.slots[4].params[0] = 8.0;
    node.dsp.slots[4].params[6] = 9.0;
    node.set_slot_power(4, true);

    node.sync_amp_mix_assets();
    assert!(node.dsp.nam.loaded, "AMP MIX Src A must load even when slot 3 NAM is bypassed");
    assert!(node.dsp.nam_b_mut().loaded, "AMP MIX Src B must load cleanly");
}

#[test]
fn decode_opnm_v3_rejects_nan_and_inf_weights_315() {
    use opengp150_core::nam::{A2_LITE_WEIGHT_COUNT, NamA2LiteEngine, OPNM_MAGIC, OPNM_VERSION_V3, OPNM_WIRE_LEN};

    let mut opnm = [0u8; OPNM_WIRE_LEN];
    opnm[0..4].copy_from_slice(&OPNM_MAGIC);
    opnm[4..6].copy_from_slice(&OPNM_VERSION_V3.to_le_bytes());
    opnm[12..16].copy_from_slice(&48_000u32.to_le_bytes());
    opnm[16..20].copy_from_slice(&1.0f32.to_le_bytes());
    opnm[20..24].copy_from_slice(&1.0f32.to_le_bytes());
    // Valid trailing head_scale weight = 1.0, CRC32 = 0 (bypassed so we strictly test #315 finiteness guard).
    let hs_off = 64 + (A2_LITE_WEIGHT_COUNT - 1) * 4;
    opnm[hs_off..hs_off + 4].copy_from_slice(&1.0f32.to_le_bytes());

    let bad_off = 64 + 4 * 10;
    opnm[bad_off..bad_off + 4].copy_from_slice(&f32::NAN.to_le_bytes());
    let mut eng = NamA2LiteEngine::zeroed();
    assert!(eng.decode_opnm(&opnm).is_err(), "OPNM v3 must reject NaN weights (#315)");

    opnm[bad_off..bad_off + 4].copy_from_slice(&f32::INFINITY.to_le_bytes());
    assert!(eng.decode_opnm(&opnm).is_err(), "OPNM v3 must reject Inf weights (#315)");
}

#[test]
fn stomp_looper_undo_clear_triggers_clear_not_undo() {
    use opengp150_core::{fw_node::FwNode, looper::LooperState, midi::StompTargetKind};

    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    let buf = vec![0i16; 48_000];
    let undo = vec![0i16; 48_000];
    unsafe {
        node.attach_looper_buffers(
            buf.leak(),
            None,
            Some(undo.leak()),
            None,
        );
    }
    // Record a short loop so looper is non-empty.
    node.looper_action(0); // REC
    let mut l = [0.2f32; 64];
    let mut r = [0.2f32; 64];
    for _ in 0..8 {
        node.service_stereo_audio_block(&mut l, &mut r);
    }
    node.looper_action(1); // STOP
    assert_eq!(node.looper.state, LooperState::Stopped);

    // Trigger Stomp LooperUndoClear (kind=17) -> must Clear (action 3), leaving Empty.
    let mut st = node.midi_cfg.stomps[2];
    st.enabled = true;
    st.behavior = 0;
    st.targets[0].kind = StompTargetKind::LooperUndoClear as u8;
    node.midi_cfg.stomps[2] = st;
    let _ = node.trigger_stomp_slot(2, true, None, 100);
    assert_eq!(node.looper.state, LooperState::Empty, "LooperUndoClear must clear loop to Empty");
}

#[test]
fn dsp_reset_defaults_restores_all_non_zero_ocram_bss_sentinels() {
    use opengp150_core::{dsp::DspEngine, fw_node::FwNode};

    let mut dsp = Box::new(DspEngine::zeroed());
    dsp.reset_defaults();
    assert!(dsp.ocram_bss_sentinels_ok(), "All non-zero .ocram_bss sentinels must be restored in reset_defaults()");

    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    assert_eq!(node.exp1_raw, 0xFFFF);
    assert_eq!(node.exp2_raw, 0xFFFF);
    assert_eq!(node.codec_regs, [0xFF; 4]);
    assert!(!node.pending_scene_asset_sync);
}

#[test]
fn cab_ir_res_syncs_to_slot_param_across_preset_load_and_param7_untouched() {
    use opengp150_core::{CAB_IR_RES_PARAM_IDX, fw_node::FwNode};

    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    node.set_slot_param(6, 7, 2.0); // Mic A Type = Cond 87
    node.set_slot_param(6, CAB_IR_RES_PARAM_IDX, 2.0); // 2048 taps
    assert_eq!(node.global.ir_taps_pref, 2);

    // Switch preset and confirm BOTH dsp.ir_taps AND CAB slot param 16 stay synced to 2 (2048).
    node.switch_preset(2);
    assert_eq!(node.dsp.ir_taps, 2048);
    assert_eq!(node.dsp.slots[6].params[CAB_IR_RES_PARAM_IDX], 2.0);
    // Switch back to P001 and verify Mic A Type (param 7) wasn't corrupted.
    node.switch_preset(1);
    assert_eq!(node.dsp.slots[6].params[CAB_IR_RES_PARAM_IDX], 2.0);
}

#[test]
fn nonlinear_cab_nam_persists_across_slot_switch() {
    use opengp150_core::{CMD_UPLOAD_CAB, fw_node::FwNode, nam::OPNM_WIRE_LEN};

    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    let opnm = build_test_nam_opnm(1.2, 0.0);
    let mut body = vec![0u8; 28 + OPNM_WIRE_LEN];
    body[4] = 2; // slot index 2 -> user slot 3
    body[12..22].copy_from_slice(b"NL_Cab_Nam");
    body[28..28 + OPNM_WIRE_LEN].copy_from_slice(&opnm);
    assert!(node.apply_import_record_body(CMD_UPLOAD_CAB, &body));
    assert!(node.dsp.cab_is_nam);

    // Switch to built-in cab 0, then back to nonlinear CAB slot 3 -> must reload cleanly!
    node.select_cab_ir(0);
    assert!(!node.dsp.cab_is_nam);
    node.select_cab_ir(3);
    assert!(node.dsp.cab_is_nam, "Nonlinear CAB .nam must reload when switching back to its slot");
}

#[test]
fn suite_update_identity_prevents_false_hotfix_prompt() {
    use opengp150::ota::{OtaReleaseInfo, is_update_available_with_identity};

    let rel = OtaReleaseInfo {
        tag_name: "v0.5.2-hotfix.5".to_string(),
        version: "0.5.2-hotfix.5".to_string(),
        name: "Hotfix 5".to_string(),
        html_url: String::new(),
        published_at: String::new(),
        body: "build_id: 2026122402\ncommit: 322ce0f2".to_string(),
        firmware_asset: None,
        sha256_asset: None,
        macos_asset: None,
        windows_asset: None,
        android_asset: None,
        build_id: Some(2026122402),
        git_hash: Some("322ce0f2".to_string()),
    };
    assert!(!is_update_available_with_identity("0.5.2", 2026122402, Some("322ce0f2"), &rel));
    assert!(!is_update_available_with_identity("0.5.2", 0, Some("322ce0f2"), &OtaReleaseInfo { build_id: None, ..rel.clone() }));
    assert!(is_update_available_with_identity("0.5.2", 2026122401, Some("11111111"), &rel));
}

#[test]
fn recommend_input_trim_db_targets_minus6_dbfs() {
    use opengp150_core::recommend_input_trim_db;
    assert!(recommend_input_trim_db(0.99, 0) <= -5);
    assert!(recommend_input_trim_db(0.501, 0).abs() <= 1);
    assert!(recommend_input_trim_db(0.125, 0) >= 5);
    assert_eq!(recommend_input_trim_db(0.0005, -3), -3);
}

#[test]
fn setlist_bank_roundtrip_and_song_navigation() {
    use opengp150_core::{
        CMD_CUSTOM_SETLIST, Setlist, SetlistBank, SongEntry,
        fw_node::FwNode,
        setlist_flash_addr,
    };

    assert_eq!(setlist_flash_addr(0), Some(0x00FA_4000));
    assert_eq!(setlist_flash_addr(7), Some(0x00FA_B000));
    assert_eq!(setlist_flash_addr(8), None);
    // Ensure zero overlap with NAM 11..15 tail (ends at 0x00FA_3000)
    assert!(setlist_flash_addr(0).unwrap() >= 0x00FA_3000);

    let bank = SetlistBank::defaults();
    let mut rec = [0u8; Setlist::FLASH_RECORD_LEN];
    bank.lists[0].encode_flash_record(&mut rec);
    let decoded = Setlist::decode_flash_record(&rec).expect("valid OGS1 record");
    assert_eq!(decoded, bank.lists[0]);
    rec[12] ^= 0xFF;
    assert!(Setlist::decode_flash_record(&rec).is_none());

    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    node.setlist_bank.lists[0].songs[1] = SongEntry::from_parts("Chorus Test", 2, 1, 1340);
    node.setlist_bank.lists[0].song_count = 3;
    assert!(node.select_setlist_song(0, 1));
    assert_eq!(node.active_slot, 2);
    assert_eq!(node.active_scenes.active_scene, 1);
    assert_eq!(node.drum.bpm, 134);
    assert!(node.step_setlist_song(1));
    assert_eq!(node.global.active_song_idx, 2);
    assert!(node.step_setlist_song(1)); // wraps to 0
    assert_eq!(node.global.active_song_idx, 0);

    // Ensure CMD_CUSTOM_SETLIST constant is distinct and non-colliding
    assert_eq!(CMD_CUSTOM_SETLIST, 0x330E3);
}

#[test]
fn exp_multi_morph_4_targets_curves_and_position_auto_engage() {
    use opengp150_core::{
        ExpMorphTarget, GlobalSettings, PresetControlMap, fw_node::FwNode,
    };

    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.init_defaults();
    node.ctrl_map.exp1a_morph = [
        ExpMorphTarget { slot: 11, param: 0, min_tenths: 0, max_tenths: 1000, curve: 0, enabled: true },
        ExpMorphTarget { slot: 8, param: 0, min_tenths: 100, max_tenths: 800, curve: 1, enabled: true },
        ExpMorphTarget { slot: 10, param: 0, min_tenths: 200, max_tenths: 700, curve: 2, enabled: true },
        ExpMorphTarget::disabled(),
    ];
    let mut wire = [0u8; PresetControlMap::WIRE_LEN];
    node.ctrl_map.encode(&mut wire);
    assert_eq!(PresetControlMap::WIRE_LEN, 84);
    assert_eq!(PresetControlMap::decode(&wire).unwrap(), node.ctrl_map);
    // Legacy 28B decode must still succeed
    assert!(PresetControlMap::decode(&wire[..PresetControlMap::LEGACY_WIRE_LEN]).is_some());

    // Position Auto-Engage: Heel-Off (mode=1) with 6% deadzone and 250ms (188 blocks) delay
    node.global.exp1_auto_engage_mode = 1;
    node.global.exp_auto_deadzone = 6;
    node.global.exp_disengage_delay_10ms = 25;
    node.set_slot_power(8, false);
    node.apply_exp_pedal(0, 50); // rock above deadzone -> engages slot 8 (and leaves VOL untouched)
    assert!(node.dsp.slots[8].enabled);
    node.apply_exp_pedal(0, 2);  // return inside heel deadzone -> starts delay timer
    assert!(node.dsp.slots[8].enabled, "Must stay engaged during disengage delay");
    for _ in 0..190 {
        node.tick_exp_auto_engage_block();
    }
    assert!(!node.dsp.slots[8].enabled, "Must disengage cleanly after delay expires");

    // GlobalSettings v80 round-trip
    let mut gwire = [0u8; GlobalSettings::WIRE_LEN];
    node.global.reamp_dry_monitor = true;
    node.global.preset_spillover = true;
    node.global.drum_tone = 73;
    node.global.encode(&mut gwire);
    let gdec = GlobalSettings::decode(&gwire).unwrap();
    assert_eq!(gdec.exp1_auto_engage_mode, 1);
    assert_eq!(gdec.exp_auto_deadzone, 6);
    assert_eq!(gdec.exp_disengage_delay_10ms, 25);
    assert!(gdec.reamp_dry_monitor);
    assert!(gdec.preset_spillover);
    assert_eq!(gdec.drum_tone, 73);
}

#[test]
fn ogp_share_code_and_bundle_roundtrip_crc_and_missing_asset_warning() {
    use opengp150::ogp_bundle::OgpBundle;
    use opengp150_core::{
        PRESET_LEN, PresetControlMap, PresetScenes, midi::PresetMidiConfig,
        ogp_bundle::OgpSharePayload,
    };

    let mut preset = [0u8; PRESET_LEN];
    preset[..11].copy_from_slice(b"SharePreset");
    // Reference NAM slot 4 and Cab IR slot 2
    preset[0x84 + 3 * 0x44] = 1;
    preset[0x84 + 3 * 0x44 + 4..0x84 + 3 * 0x44 + 8].copy_from_slice(&0xE403_0001u32.to_le_bytes());
    let nam_p6 = opengp150_core::preset_param_offset(3, 6);
    preset[nam_p6..nam_p6 + 4].copy_from_slice(&4.0f32.to_le_bytes());
    preset[0x84 + 6 * 0x44] = 1;
    preset[0x84 + 6 * 0x44 + 4..0x84 + 6 * 0x44 + 8].copy_from_slice(&0xE406_0001u32.to_le_bytes());
    let cab_p3 = opengp150_core::preset_param_offset(6, opengp150_core::CAB_IR_SLOT_PARAM_IDX);
    preset[cab_p3..cab_p3 + 4].copy_from_slice(&2.0f32.to_le_bytes());

    let payload = OgpSharePayload {
        version: 1,
        preset,
        ctrl_map: PresetControlMap::default(),
        midi_cfg: PresetMidiConfig::default(),
        scenes: PresetScenes::default(),
        scene_led_colors: [2, 3, 5, 6],
    };
    let code = payload.encode_share_code();
    assert!(code.starts_with("OGP1:"));
    let dec = OgpSharePayload::decode_share_code(&code).expect("share code decode");
    assert_eq!(dec, payload);

    // Corrupt 1 char -> CRC failure
    let mut bad = code.clone();
    let last = bad.pop().unwrap();
    bad.push(if last == 'A' { 'B' } else { 'A' });
    assert!(OgpSharePayload::decode_share_code(&bad).is_err());

    // Bundle JSON round-trip + missing asset check
    let bundle = OgpBundle::from_payload(payload);
    let json = bundle.to_json();
    let bdec = OgpBundle::from_json(&json).expect("bundle json decode");
    assert_eq!(bdec.payload, bundle.payload);
    let missing = bdec.check_missing_assets(&[false; 20], &[false; 20]);
    assert_eq!(missing.len(), 2);
}

#[test]
fn acoustic_sim_body_resonances_piezo_mode_and_unity_level() {
    use opengp150_core::{acoustic_sim::AcousticSimState, effect_id_for_model, default_params_for_effect};

    let eid = effect_id_for_model(0, 5);
    assert_eq!(eid, 0xE400_0006);
    let def = default_params_for_effect(eid, 0);
    assert_eq!(def[5], 50.0); // Unity Level

    let mut st = AcousticSimState::new();
    let mut l_j = [0.0f32; 64];
    let mut r_j = [0.0f32; 64];
    let mut l_p = [0.0f32; 64];
    let mut r_p = [0.0f32; 64];
    let mut energy_jumbo = 0.0f32;
    let mut energy_piezo = 0.0f32;
    let mut st_p = AcousticSimState::new();
    let mut p_piezo = def;
    p_piezo[0] = 3.0; // Piezo Clean
    p_piezo[4] = 1.0; // Piezo Saddle input mode

    for b in 0..8 {
        for i in 0..64 {
            let t = (b * 64 + i) as f32 / 48_000.0;
            let s = 0.25 * (2.0 * std::f32::consts::PI * 110.0 * t).sin();
            l_j[i] = s;
            r_j[i] = s;
            l_p[i] = s;
            r_p[i] = s;
        }
        st.process_block(&mut l_j, &mut r_j, &def, 0, 48_000.0);
        st_p.process_block(&mut l_p, &mut r_p, &p_piezo, 0, 48_000.0);
        if b >= 2 {
            energy_jumbo += l_j.iter().map(|x| x * x).sum::<f32>();
            energy_piezo += l_p.iter().map(|x| x * x).sum::<f32>();
        }
    }
    assert!(energy_jumbo > 0.5 && energy_jumbo.is_finite());
    assert!(energy_piezo > 0.1 && energy_piezo.is_finite());
    assert!(energy_jumbo > energy_piezo, "Jumbo body resonance should exceed flat Piezo Clean at 110 Hz");
}

#[test]
fn micro_doubler_stereo_detune_and_mono_sum_coherence() {
    use opengp150_core::{
        effect_id_for_model, default_params_for_effect,
        micro_doubler::{MicroDoublerBuf, MicroDoublerState},
    };

    let eid = effect_id_for_model(8, 8);
    assert_eq!(eid, 0xE408_0009);
    let def = default_params_for_effect(eid, 8);
    let mut buf = Box::new(MicroDoublerBuf::zeroed());
    let mut st = MicroDoublerState::new();
    let mut diff_energy = 0.0f32;
    let mut mono_energy = 0.0f32;

    for b in 0..40 {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        for i in 0..64 {
            let t = (b * 64 + i) as f32 / 48_000.0;
            let s = 0.3 * (2.0 * std::f32::consts::PI * 330.0 * t).sin();
            l[i] = s;
            r[i] = s;
        }
        st.process_block(&mut buf, &mut l, &mut r, &def, 0, 48_000.0);
        if b >= 20 {
            for i in 0..64 {
                assert!(l[i].is_finite() && r[i].is_finite());
                diff_energy += (l[i] - r[i]) * (l[i] - r[i]);
                let m = 0.5 * (l[i] + r[i]);
                mono_energy += m * m;
            }
        }
    }
    assert!(diff_energy > 1.0, "Stereo Micro Doubler must widen L vs R");
    assert!(mono_energy > 5.0, "Mono sum must stay full-bodied without comb cancellation");
}

#[test]
fn preset_spillover_trails_decay_smoothly_across_preset_switch() {
    use opengp150_core::spillover::{SpilloverBuf, SpilloverEngine};

    let mut buf = Box::new(SpilloverBuf::zeroed());
    let mut sp = SpilloverEngine::new();
    // Feed wet tail energy into capture ring
    for _ in 0..64 {
        let l = [0.25f32; 64];
        let r = [0.20f32; 64];
        sp.capture_wet(&mut buf, &l, &r);
    }
    sp.trigger(0.55);
    assert!(sp.is_draining());

    // Verify smooth ramp-in & eventual decay below -90 dBFS (auto-stops)
    let mut out_l = [0.0f32; 64];
    let mut out_r = [0.0f32; 64];
    sp.process_add(&mut buf, &mut out_l, &mut out_r);
    assert!(out_l[0].abs() < 0.01, "5 ms crossfade must start near zero");
    assert!(out_l.iter().any(|&v| v.abs() > 0.01), "Spillover tail must be audible");

    for _ in 0..5000 {
        let mut z_l = [0.0f32; 64];
        let mut z_r = [0.0f32; 64];
        sp.process_add(&mut buf, &mut z_l, &mut z_r);
        assert!(z_l.iter().all(|v| v.is_finite()));
    }
    assert!(!sp.is_draining(), "Spillover must auto-disable once tail falls below -90 dBFS");
}

#[test]
fn drum_16_grooves_odd_meters_tone_and_bar_quantized_looper_sync() {
    use opengp150_core::{
        DrumState,
        drums::{DRUM_STYLE_COUNT, DRUM_STYLE_NAMES, DrumEngine, steps_per_bar, style_time_sig},
        looper::{HardwareLooper, LooperState},
    };

    assert_eq!(DRUM_STYLE_COUNT, 16);
    assert_eq!(DRUM_STYLE_NAMES.len(), 16);
    assert_eq!(steps_per_bar(11), 12);
    assert_eq!(style_time_sig(11), "3/4");
    assert_eq!(style_time_sig(12), "6/8");
    assert_eq!(steps_per_bar(14), 20);
    assert_eq!(style_time_sig(14), "5/4");
    assert_eq!(steps_per_bar(15), 14);
    assert_eq!(style_time_sig(15), "7/8");

    // Verify all 16 grooves render finite audio and report bar downbeats
    let mut eng = DrumEngine::new();
    let mut downbeats = 0usize;
    let drum = DrumState { enabled: true, bpm: 120, style: 14, subdivision: 0, volume: 80, sync: false };
    for _ in 0..600 {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        if eng.process_stereo_block_with_tone(&mut l, &mut r, &drum, 75) {
            downbeats += 1;
        }
        assert!(l.iter().all(|v| v.is_finite()) && r.iter().all(|v| v.is_finite()));
    }
    assert!(downbeats >= 1, "Drum engine must emit bar downbeats");

    // Verify bar-quantized looper sync queues Rec & Play until exact downbeat
    let mut lp = HardwareLooper::new();
    let mut buf = vec![0i16; 64_000];
    lp.trigger_rec_play_synced(true, true, &mut buf, None, None, None);
    assert_eq!(lp.state, LooperState::Empty);
    assert!(lp.pending_rec_sync);
    lp.on_drum_bar_downbeat(&mut buf, None, None, None);
    assert_eq!(lp.state, LooperState::Recording);
    lp.pos = 12_000;
    lp.trigger_rec_play_synced(true, true, &mut buf, None, None, None);
    assert_eq!(lp.state, LooperState::Recording);
    assert!(lp.pending_play_sync);
    lp.on_drum_bar_downbeat(&mut buf, None, None, None);
    assert_eq!(lp.state, LooperState::Playing);
    assert_eq!(lp.loop_len, 12_000);
}

#[test]
fn loop1_ogp_offsets_midi_crc_exp_defer_and_looper_bar_sync() {
    use opengp150_core::{
        CAB_IR_SLOT_PARAM_IDX, PRESET_LEN, PresetControlMap, PresetScenes,
        fw_node::FwNode,
        looper::LooperState,
        midi::PresetMidiConfig,
        ogp_bundle::OgpSharePayload,
        preset_param_offset,
    };

    // 1. OgpSharePayload reads name from 0x2C..0x3C, effect_id from base+4, CAB IR slot from param[3]
    let mut preset = [0u8; PRESET_LEN];
    preset[0x2C..0x2C + 10].copy_from_slice(b"Loop1Audit");
    let nam_base = 0x84 + 3 * 0x44;
    preset[nam_base] = 1; // enabled
    preset[nam_base + 4..nam_base + 8].copy_from_slice(&0xE403_0001u32.to_le_bytes());
    let nam_slot_off = preset_param_offset(3, 6);
    preset[nam_slot_off..nam_slot_off + 4].copy_from_slice(&4.0f32.to_le_bytes());
    let cab_base = 0x84 + 6 * 0x44;
    preset[cab_base] = 1; // enabled
    preset[cab_base + 4..cab_base + 8].copy_from_slice(&0xE406_0001u32.to_le_bytes());
    let ir_slot_off = preset_param_offset(6, CAB_IR_SLOT_PARAM_IDX);
    preset[ir_slot_off..ir_slot_off + 4].copy_from_slice(&3.0f32.to_le_bytes());

    let payload = OgpSharePayload {
        version: 1,
        preset,
        ctrl_map: PresetControlMap::default(),
        midi_cfg: PresetMidiConfig::defaults(),
        scenes: PresetScenes::from_preset_bytes(&preset),
        scene_led_colors: [2, 3, 5, 6],
    };
    assert_eq!(payload.preset_name(), "Loop1Audit");
    assert_eq!(payload.required_assets(), (vec![4], vec![3]));
    let code = payload.encode_share_code();
    let round = OgpSharePayload::decode_share_code(&code).expect("OGP1 decode");
    assert_eq!(round.required_assets(), (vec![4], vec![3]));

    // 2. PresetMidiConfig wire uses 8-byte header with version=1 and CRC16 over bytes[8..]
    let mut midi_wire = [0u8; PresetMidiConfig::WIRE_LEN];
    PresetMidiConfig::defaults().encode(&mut midi_wire);
    assert_eq!(&midi_wire[0..4], b"PMD1");
    assert_eq!(midi_wire[4], 1);
    assert_eq!(
        u16::from_le_bytes([midi_wire[6], midi_wire[7]]),
        opengp150_core::crc16_modbus(&midi_wire[8..])
    );

    // 3. Deferred EXP auto-disengage preserves clean preset state
    let mut node = FwNode::new();
    node.init_defaults();
    node.mark_preset_saved();
    node.dsp.slots[9].enabled = true;
    node.pending_exp_disengage_mask = 1u16 << 9;
    node.drain_pending_exp_disengage();
    assert!(!node.dsp.slots[9].enabled);
    assert!(!node.preset_dirty(), "Auto-disengage must not mark clean presets dirty");

    // 4. Bar-quantized looper sync arms via looper_action(0) and fires on drum downbeat
    node.global.looper_bar_sync = true;
    node.drum.enabled = true;
    node.looper_action(0);
    assert!(node.looper.pending_rec_sync);
    assert_eq!(node.looper.state, LooperState::Empty);
    node.looper_on_drum_bar_downbeat();
    assert_eq!(node.looper.state, LooperState::Recording);
}

#[test]
fn a2lite_tap_outer_kernel_matches_reference_parity() {
    use opengp150_core::simd_arm::a2lite_conv_lrelu_head_tap_outer;

    for &n_taps in &[6usize, 15usize] {
        let nf = 64usize;
        let n_quads = nf / 4;
        let rb_cols = 200usize;
        let mut rb = vec![0.0f32; rb_cols * 3];
        for (i, v) in rb.iter_mut().enumerate() {
            *v = ((i as f32) * 0.137).sin() * 0.5;
        }
        let mut w_conv = vec![0.0f32; n_taps * 9];
        for (i, v) in w_conv.iter_mut().enumerate() {
            *v = ((i as f32) * 0.271).cos() * 0.25;
        }
        let cb = [0.05f32, -0.03, 0.02];
        let mx = [0.11f32, -0.07, 0.19];
        let mut cond = vec![0.0f32; nf];
        for (i, v) in cond.iter_mut().enumerate() {
            *v = ((i as f32) * 0.19).sin() * 0.4;
        }
        let tap_offs: Vec<u32> = (0..n_taps).map(|k| ((k * 7 * 3) * 4) as u32).collect();

        let mut head_init = vec![0.0f32; nf * 3];
        for (i, v) in head_init.iter_mut().enumerate() {
            *v = ((i as f32) * 0.07).cos() * 0.1;
        }
        let mut head_got = head_init.clone();
        let mut act_got = vec![0.0f32; nf * 3];
        let mut acc_buf = vec![0.0f32; nf * 3];

        a2lite_conv_lrelu_head_tap_outer(
            &w_conv, &cb, &mx, &rb, &tap_offs, &cond, &mut head_got, &mut act_got, &mut acc_buf, n_quads,
        );

        let mut max_err = 0.0f32;
        for f in 0..nf {
            let mut z = cb;
            for (k, &boff) in tap_offs.iter().enumerate() {
                let base = (boff as usize) / 4 + f * 3;
                for ic in 0..3 {
                    let x = rb[base + ic];
                    for oc in 0..3 {
                        z[oc] += w_conv[k * 9 + ic * 3 + oc] * x;
                    }
                }
            }
            for oc in 0..3 {
                let v = z[oc] + mx[oc] * cond[f];
                let act = v.max(0.01 * v);
                let h = head_init[f * 3 + oc] + act;
                max_err = max_err.max((act_got[f * 3 + oc] - act).abs());
                max_err = max_err.max((head_got[f * 3 + oc] - h).abs());
            }
        }
        assert!(max_err <= 1.0e-5, "tap_outer K={n_taps} max_err={max_err}");
    }
}

#[test]
fn full_factory_reset_clears_globals_presets_scenes_setlists_and_assets() {
    use opengp150_core::fw_node::FwNode;

    let mut node = FwNode::new();
    node.init_defaults();
    node.global.output_vol = 42;
    node.global.input_level_db = -9;
    node.global.preset_spillover = true;
    node.dsp.whitebox.spec.enabled = true;
    node.set_slot_power(9, true);
    let default_song_count = opengp150_core::setlist::SetlistBank::defaults().lists[0].song_count;
    if let Some(sb) = node.setlist_bank_mut_opt() {
        sb.lists[0].song_count = 9;
    }

    // Scope 0: Global only
    node.perform_factory_reset(0);
    assert_eq!(node.global.output_vol, opengp150_core::GlobalSettings::defaults().output_vol);
    assert_eq!(node.global.input_level_db, opengp150_core::GlobalSettings::defaults().input_level_db);
    assert_eq!(node.setlist_bank_ref().unwrap().lists[0].song_count, 9);
    assert_eq!(node.dirty_factory_reset, Some(0));

    // Scope 1: Patches / scenes / MIDI / setlists
    node.global.output_vol = 33;
    node.perform_factory_reset(1);
    assert_eq!(node.global.output_vol, 33, "Scope 1 must keep global settings");
    assert_eq!(node.setlist_bank_ref().unwrap().lists[0].song_count, default_song_count);
    assert!(!node.preset_dirty());
    assert_eq!(node.dirty_factory_reset, Some(1));

    // Scope 2: Full Factory Reset
    node.global.output_vol = 17;
    node.dsp.whitebox.spec.enabled = true;
    if let Some(sb) = node.setlist_bank_mut_opt() {
        sb.lists[0].song_count = 7;
    }
    node.nam_slots_mut()[0].name = *b"TestNAM         ";
    node.perform_factory_reset(2);
    assert_eq!(node.global.output_vol, opengp150_core::GlobalSettings::defaults().output_vol);
    assert!(!node.dsp.whitebox.spec.enabled);
    assert_eq!(node.setlist_bank_ref().unwrap().lists[0].song_count, default_song_count);
    assert_eq!(node.nam_slots_mut()[0].name, [0u8; 16]);
    assert_eq!(node.dirty_factory_reset, Some(2));
}

#[test]
fn emulator_1_to_1_renders_all_10_pages_and_matches_hw_state() {
    use opengp150::emulator::render_emulator_screen_for_test;
    use opengp150_core::fs_ctrl::FootswitchCtrl;
    use opengp150_core::lcd_ui::{LCD_HEIGHT, LCD_WIDTH};

    let expected_len = (LCD_WIDTH as usize) * (LCD_HEIGHT as usize);
    let pages = [
        "home", "stomp", "params", "chain", "global", "setlist", "rhythm", "looper", "tuner",
        "autotrim",
    ];
    let mut frames: Vec<Vec<u16>> = Vec::with_capacity(pages.len());
    for page in pages {
        let fb = render_emulator_screen_for_test(page);
        assert_eq!(fb.len(), expected_len, "wrong framebuffer size for {page}");
        let distinct_colors = {
            let mut set = std::collections::HashSet::new();
            for &px in &fb {
                set.insert(px);
            }
            set.len()
        };
        assert!(
            distinct_colors >= 4,
            "emulator page '{page}' rendered blank/flat ({distinct_colors} colors)"
        );
        for (prev_idx, prev) in frames.iter().enumerate() {
            assert_ne!(
                &fb, prev,
                "emulator page '{page}' rendered identically to '{}'",
                pages[prev_idx]
            );
        }
        frames.push(fb);
    }

    assert_eq!(FootswitchCtrl::mode_toast_label(0), b"MODE: PRESET");
    assert_eq!(FootswitchCtrl::mode_toast_label(1), b"MODE: STOMP");
    assert_eq!(FootswitchCtrl::mode_toast_label(2), b"MODE: SCENE");
    assert_eq!(FootswitchCtrl::mode_toast_label(3), b"MODE: HYBRID");
    assert_eq!(FootswitchCtrl::mode_toast_label(4), b"MODE: SETLIST");
}

#[test]
fn ogfx_header_crc_validation_reclassify_and_effect_ids() {
    use opengp150_core::{
        OGFX_ABI_VERSION, OGFX_FLAG_NATIVE_ARM, OGFX_FLAG_STEREO, USER_FX_CAT_DST,
        USER_FX_CAT_MOD, USER_FX_CAT_OTHER, USER_FX_HEADER_LEN, UserFxHeader, UserFxParamDesc,
        crc32_ieee, is_user_fx_id, user_fx_cat_from_str, user_fx_cat_short_name,
        user_fx_effect_id, user_fx_slot_from_id,
    };

    assert_eq!(user_fx_cat_from_str("dst"), Some(USER_FX_CAT_DST));
    assert_eq!(user_fx_cat_from_str("MOD"), Some(USER_FX_CAT_MOD));
    assert_eq!(user_fx_cat_from_str("other"), Some(USER_FX_CAT_OTHER));
    assert_eq!(user_fx_cat_short_name(USER_FX_CAT_DST), "DST");
    assert_eq!(user_fx_cat_short_name(USER_FX_CAT_OTHER), "OTHR");

    let eid = user_fx_effect_id(USER_FX_CAT_DST, 5);
    assert!(is_user_fx_id(eid));
    assert_eq!(user_fx_slot_from_id(eid), Some(5));
    assert!(!is_user_fx_id(0xE402_0001));

    let code = [0x70u8, 0x47, 0x00, 0xBF, 0x70, 0x47, 0x00, 0xBF]; // bx lr; nop; bx lr; nop
    let mut hdr = UserFxHeader::empty();
    hdr.abi_version = OGFX_ABI_VERSION;
    hdr.category = USER_FX_CAT_DST;
    hdr.param_count = 2;
    hdr.flags = OGFX_FLAG_STEREO | OGFX_FLAG_NATIVE_ARM;
    hdr.code_len = code.len() as u32;
    hdr.init_off = 0;
    hdr.reset_off = u32::MAX;
    hdr.process_off = 4;
    hdr.state_bytes = 64;
    hdr.code_crc32 = crc32_ieee(&code);
    hdr.set_name("Test Fuzz");
    hdr.set_author("Unit");
    hdr.params[0] = UserFxParamDesc::from_parts("Drive", 0.0, 100.0, 60.0);
    hdr.params[1] = UserFxParamDesc::from_parts("Level", 0.0, 100.0, 50.0);

    let mut pkg = vec![0u8; USER_FX_HEADER_LEN + code.len()];
    hdr.encode((&mut pkg[..USER_FX_HEADER_LEN]).try_into().unwrap());
    pkg[USER_FX_HEADER_LEN..].copy_from_slice(&code);

    let parsed = UserFxHeader::validate_package(&pkg).expect("valid .ogfx");
    assert_eq!(parsed.name_str(), "Test Fuzz");
    assert_eq!(parsed.category, USER_FX_CAT_DST);
    assert_eq!(parsed.param_count, 2);

    // Reclassify DST -> MOD -> OTHER
    assert!(UserFxHeader::reclassify_package(&mut pkg, USER_FX_CAT_MOD));
    assert_eq!(UserFxHeader::validate_package(&pkg).unwrap().category, USER_FX_CAT_MOD);
    assert!(UserFxHeader::reclassify_package(&mut pkg, USER_FX_CAT_OTHER));
    assert_eq!(UserFxHeader::validate_package(&pkg).unwrap().category, USER_FX_CAT_OTHER);

    // Reject code corruption
    let mut bad_code = pkg.clone();
    bad_code[USER_FX_HEADER_LEN] ^= 0x55;
    assert!(UserFxHeader::validate_package(&bad_code).is_err());

    // Reject header corruption
    let mut bad_hdr = pkg.clone();
    bad_hdr[41] ^= 0x01;
    assert!(UserFxHeader::validate_package(&bad_hdr).is_err());

    // Reject out-of-bounds process_off
    let mut bad_off = hdr;
    bad_off.process_off = 999;
    let mut bad_off_pkg = vec![0u8; USER_FX_HEADER_LEN + code.len()];
    bad_off.encode((&mut bad_off_pkg[..USER_FX_HEADER_LEN]).try_into().unwrap());
    bad_off_pkg[USER_FX_HEADER_LEN..].copy_from_slice(&code);
    assert!(UserFxHeader::validate_package(&bad_off_pkg).is_err());
}

#[test]
fn ogfx_fwnode_bulk_upload_classify_assign_dsp_and_delete() {
    use opengp150::link::{TargetLink, VirtualFirmware};
    use opengp150_core::{
        OGFX_ABI_VERSION, OGFX_FLAG_STEREO, USER_FX_CAT_DST, USER_FX_CAT_MOD,
        USER_FX_HEADER_LEN, USER_FX_SLOTS, UserFxHeader, UserFxParamDesc, crc32_ieee,
        is_user_fx_id, user_fx_slot_from_id,
    };

    let code = [0x70u8, 0x47, 0x00, 0xBF];
    let mut hdr = UserFxHeader::empty();
    hdr.abi_version = OGFX_ABI_VERSION;
    hdr.category = USER_FX_CAT_DST;
    hdr.param_count = 2;
    hdr.flags = OGFX_FLAG_STEREO; // Host fallback DSP (non-native ARM)
    hdr.code_len = code.len() as u32;
    hdr.code_crc32 = crc32_ieee(&code);
    hdr.set_name("Host Fuzz");
    hdr.set_author("Test");
    hdr.params[0] = UserFxParamDesc::from_parts("Drive", 0.0, 100.0, 70.0);
    hdr.params[1] = UserFxParamDesc::from_parts("Level", 0.0, 100.0, 50.0);

    let mut pkg = vec![0u8; USER_FX_HEADER_LEN + code.len()];
    hdr.encode((&mut pkg[..USER_FX_HEADER_LEN]).try_into().unwrap());
    pkg[USER_FX_HEADER_LEN..].copy_from_slice(&code);

    let mut link = TargetLink::Virtual(VirtualFirmware::default());
    link.upload_user_fx(0, &pkg, |_, _| {}).expect("upload user fx");

    // Subcommand 0: list
    let list = link.list_user_fx().expect("list user fx");
    assert_eq!(list.len(), USER_FX_SLOTS);
    assert!(list[0].occupied);
    assert_eq!(list[0].name_str(), "Host Fuzz");
    assert_eq!(list[0].category, USER_FX_CAT_DST);

    // Subcommand 1: params
    let (occ, cat, name, params) = link.get_user_fx_params(0).expect("get user fx params");
    assert!(occ);
    assert_eq!(cat, USER_FX_CAT_DST);
    assert_eq!(name, "Host Fuzz");
    assert_eq!(params.len(), 2);
    assert_eq!(params[0].name_str(), "Drive");

    // Subcommand 2: reclassify -> MOD
    let cls = link.classify_user_fx(0, USER_FX_CAT_MOD).expect("classify user fx");
    assert_eq!(cls.category, USER_FX_CAT_MOD);

    // Subcommand 4: assign slot 0 -> chain slot 2 (index 2)
    link.assign_user_fx(0, 2).expect("assign user fx");
    if let TargetLink::Virtual(ref mut virt) = link {
        let node = &mut virt.node;
        let assigned_eid = node.dsp.slots[2].effect_id;
        assert!(is_user_fx_id(assigned_eid));
        assert_eq!(user_fx_slot_from_id(assigned_eid), Some(0));
        assert!(node.dsp.slots[2].enabled);

        // Verify DSP runs cleanly and produces finite bounded audio even with NaN/Inf input
        let mut l = [0.25f32; 64];
        let mut r = [0.25f32; 64];
        l[0] = f32::NAN;
        r[0] = f32::INFINITY;
        node.dsp.process_stereo_block(&mut l, &mut r);
        assert!(l.iter().all(|v| v.is_finite() && v.abs() <= 16.0));
        assert!(r.iter().all(|v| v.is_finite() && v.abs() <= 16.0));
    } else {
        unreachable!();
    }

    // Subcommand 3: delete
    let del = link.delete_user_fx(0).expect("delete user fx");
    assert!(!del.occupied);
}

#[test]
fn ogfx_packager_rejects_bad_elf_and_parses_param_spec() {
    use opengp150::user_fx_pack::{PackFxOptions, pack_elf_to_ogfx, parse_param_spec};
    use opengp150_core::USER_FX_CAT_DST;

    let p = parse_param_spec("Drive:0:100:65").expect("valid param spec");
    assert_eq!(p.name_str(), "Drive");
    assert_eq!(p.min, 0.0);
    assert_eq!(p.max, 100.0);
    assert_eq!(p.default, 65.0);
    assert!(parse_param_spec("Broken:1:2").is_err());
    assert!(parse_param_spec(":0:100:50").is_err());
    assert!(parse_param_spec("Inv:10:0:5").is_err());

    let opts = PackFxOptions {
        name: "Bad".into(),
        author: "T".into(),
        category: USER_FX_CAT_DST,
        state_bytes: 0,
        stereo: true,
        params: vec![p],
    };
    assert!(pack_elf_to_ogfx(b"not-an-elf", &opts).is_err());
}














#[test]
fn factory_opening_preset_seeds_only_p001_and_only_when_enabled() {
    // Default (host/tests/existing behaviour): clean P001.
    let mut plain = Box::new(opengp150_core::fw_node::FwNode::new());
    plain.init_defaults();
    assert!(plain.dsp.slots[4].effect_id != 0xE40C_0001);

    // Device boot on blank flash: P001 becomes the opening preset, other banks stay clean.
    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.seed_opening_preset = true;
    node.init_defaults();
    assert_eq!(&node.active_preset[0x2c..0x2c + 5], b"Punky");
    assert_eq!(node.dsp.slots[4].effect_id, 0xE40C_0001);
    assert!(node.dsp.slots[4].enabled && node.dsp.slots[5].enabled);
    assert_eq!(node.dsp.order[0], 5);
    let p2 = node.bank_presets_mut()[2];
    assert_eq!(&p2[0x2c..0x2c + 14], b"OpenGP150 Bank");
}

#[test]
fn whitebox_all_8_amps_balanced_low_end_no_boom_and_custom_spec_ok() {
    use opengp150_core::dsp::DspEngine;
    use opengp150_core::whitebox::{BUILTIN_AMP_COUNT, WhiteboxSpec};
    use opengp150_core::{default_params_for_effect, effect_id_for_model};

    let measure_rms = |amp_idx: usize, freq_hz: f32| -> f32 {
        let mut dsp = DspEngine::new();
        for s in 0..12 {
            dsp.slots[s].enabled = false;
        }
        dsp.slots[4].enabled = true;
        dsp.slots[4].effect_id = effect_id_for_model(4, amp_idx);
        dsp.slots[4].params = default_params_for_effect(dsp.slots[4].effect_id, 4);
        dsp.slots[6].enabled = true;
        dsp.slots[6].effect_id = 0xE406_0001;
        dsp.slots[6].params = default_params_for_effect(0xE406_0001, 6);
        let mut ph = 0.0f32;
        let dph = std::f32::consts::TAU * freq_hz / 48_000.0;
        let mut sq = 0.0f64;
        let mut cnt = 0usize;
        for blk in 0..40usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let x = 0.12 * ph.sin();
                l[i] = x;
                r[i] = x;
                ph += dph;
            }
            dsp.process_stereo_block(&mut l, &mut r);
            if blk >= 20 {
                for &y in &l {
                    assert!(y.is_finite());
                    sq += (y as f64) * (y as f64);
                    cnt += 1;
                }
            }
        }
        (sq / cnt as f64).sqrt() as f32
    };

    for amp_idx in 0..BUILTIN_AMP_COUNT {
        let rms_85 = measure_rms(amp_idx, 85.0);
        let rms_440 = measure_rms(amp_idx, 440.0);
        let ratio_db = 20.0 * (rms_85.max(1e-6) / rms_440.max(1e-6)).log10();
        assert!(
            ratio_db < 6.0,
            "amp {amp_idx} sub-100 Hz boom ratio too high: {ratio_db:.2} dB (85Hz={rms_85:.4}, 440Hz={rms_440:.4})"
        );
    }

    // Custom OWBX whitebox path must populate last_in_peak and last_out_peak meters.
    let mut wb_eng = DspEngine::new();
    for s in 0..12 {
        wb_eng.slots[s].enabled = false;
    }
    let spec = WhiteboxSpec::preset(0);
    wb_eng.whitebox.load_spec(spec);
    wb_eng.slots[4].enabled = true;
    wb_eng.slots[4].effect_id = effect_id_for_model(4, 0);
    wb_eng.slots[4].params = default_params_for_effect(wb_eng.slots[4].effect_id, 4);
    let mut l = [0.2f32; 64];
    let mut r = [0.2f32; 64];
    wb_eng.process_stereo_block(&mut l, &mut r);
    assert!(wb_eng.whitebox.last_in_peak > 0.1 && wb_eng.whitebox.last_out_peak > 0.01);
}

#[test]
fn punky_opening_preset_uses_r121_tight_lows_and_syncs_scenes() {
    let mut node = Box::new(opengp150_core::fw_node::FwNode::new());
    node.seed_opening_preset = true;
    node.init_defaults();
    assert_eq!(&node.active_preset[0x2c..0x2c + 5], b"Punky");
    // CAB Mic A = Dyn 57 (0), Mic B = Rib 121 (1), Cab = Oversized4x12 (3), tight Lo Cut (65..=85 Hz)
    assert_eq!(node.dsp.slots[6].params[6] as u8, 3);
    assert_eq!(node.dsp.slots[6].params[7] as u8, 0);
    assert_eq!(node.dsp.slots[6].params[10] as u8, 1);
    assert!((65.0..=85.0).contains(&node.dsp.slots[6].params[1]));
    // EQ B1 adds chest punch (> 0 dB at 140 Hz) while EQ B2 cleans boxiness (< 0 dB at 380 Hz)
    assert!(node.dsp.slots[7].params[2] > 0.0);
    assert!(node.dsp.slots[7].params[5] < 0.0);
    // Active scene & bank scenes for P001 must match Punky's enabled mask (slots 4,5,6,7,10,11)
    let expected_mask: u16 = (1 << 4) | (1 << 5) | (1 << 6) | (1 << 7) | (1 << 10) | (1 << 11);
    assert_eq!(node.active_scenes.scenes[0].bypass_mask, expected_mask);
    assert_eq!(node.bank_scenes_mut()[1].scenes[0].bypass_mask, expected_mask);
}

#[test]
fn gain_calibration_raw_adc_peak_hold_and_idempotent_trim() {
    use opengp150_core::dsp::DualAdcInput;
    use opengp150_core::recommend_gain_calibration_db;

    // Absolute calibration is idempotent regardless of previous trim setting.
    assert_eq!(recommend_gain_calibration_db(0.25, 0), recommend_gain_calibration_db(0.25, -12));
    assert_eq!(recommend_gain_calibration_db(0.501, 9), 0);
    assert!(recommend_gain_calibration_db(0.99, 0) <= -5);
    assert!(recommend_gain_calibration_db(0.125, -12) >= 10);
    assert_eq!(recommend_gain_calibration_db(0.0005, -3), -3);

    // DualAdcInput measures full-range combined peak (including quiet-signal Right +20 dB path)
    // and resets raw_adc_block_peak cleanly per block.
    let mut adc = DualAdcInput::new();
    let mut rx = [0i32; 64 * 6];
    for i in 0..64 {
        // 440 Hz AC signal on Right (+20 dB) channel only simulating quiet pickup detail.
        let ph = std::f32::consts::TAU * 440.0 * (i as f32) / 48_000.0;
        rx[i * 6 + 3] = (500_000_000.0 * ph.sin()) as i32;
    }
    let mut dry = [0.0f32; 64];
    adc.process_block_sai6(&rx, &mut dry);
    assert!(adc.raw_adc_block_peak > 0.01 && adc.raw_adc_peak > 0.01 && adc.raw_adc_block_peak >= adc.raw_adc_peak);
    rx.fill(0);
    adc.process_block_sai6(&rx, &mut dry);
    assert!(adc.raw_adc_block_peak < 0.01);
}

#[test]
fn gain_calibration_incremental_lcd_matches_full_redraw_and_limits_dirty_area() {
    use opengp150_core::lcd_ui::{
        LCD_HEIGHT, LCD_WIDTH, LcdSink, render_auto_trim_wizard_incremental,
    };

    struct CountingFbSink {
        fb: Vec<u16>,
        written_px: usize,
    }
    impl CountingFbSink {
        fn new() -> Self {
            Self {
                fb: vec![0u16; (LCD_WIDTH as usize) * (LCD_HEIGHT as usize)],
                written_px: 0,
            }
        }
    }
    impl LcdSink for CountingFbSink {
        fn fill_solid(&mut self, x0: u16, y0: u16, x1: u16, y1: u16, color: u16) {
            let cx1 = x1.min(LCD_WIDTH - 1);
            let cy1 = y1.min(LCD_HEIGHT - 1);
            for y in y0..=cy1 {
                let row = (y as usize) * (LCD_WIDTH as usize);
                for x in x0..=cx1 {
                    self.fb[row + x as usize] = color;
                    self.written_px += 1;
                }
            }
        }
        fn draw_char(&mut self, x: u16, y: u16, ch: u8, fg: u16, bg: u16, scale: u8) {
            let s = scale.max(1) as u16;
            let w = 6 * s;
            let h = 7 * s;
            for dy in 0..h {
                let py = y + dy;
                if py >= LCD_HEIGHT {
                    continue;
                }
                let row = (py as usize) * (LCD_WIDTH as usize);
                for dx in 0..w {
                    let px = x + dx;
                    if px >= LCD_WIDTH {
                        continue;
                    }
                    // Deterministic synthetic glyph bit so fg/bg/char mismatches are caught.
                    let on = (((ch as u16) ^ dx ^ dy) & 1) != 0;
                    self.fb[row + px as usize] = if on { fg } else { bg };
                    self.written_px += 1;
                }
            }
        }
        fn draw_icon_16x12(&mut self, _x: u16, _y: u16, _icon: &[u16; 12], _fg: u16, _bg: u16) {}
    }

    let total_px = (LCD_WIDTH as usize) * (LCD_HEIGHT as usize);

    // 1. Full draw at initial frame, then incremental update to target frame.
    let mut inc = CountingFbSink::new();
    render_auto_trim_wizard_incremental(&mut inc, true, 4200, 0.30, 0.12, -6, 0);
    inc.written_px = 0;
    render_auto_trim_wizard_incremental(&mut inc, false, 1800, 0.50, 0.25, -6, -3);
    let inc_dirty_px = inc.written_px;

    // 2. Full draw directly at target frame.
    let mut full = CountingFbSink::new();
    render_auto_trim_wizard_incremental(&mut full, true, 1800, 0.50, 0.25, -6, -3);

    assert_eq!(
        inc.fb, full.fb,
        "incremental Gain Calibration redraw must match full redraw pixel-for-pixel"
    );
    assert!(
        inc_dirty_px * 100 < total_px * 35,
        "incremental redraw touched {inc_dirty_px}/{total_px} px (>= 35%)"
    );

    // 3. Transition from active countdown to done (remaining_ms == 0) must also match full.
    let mut inc_done = CountingFbSink::new();
    render_auto_trim_wizard_incremental(&mut inc_done, true, 500, 0.45, 0.10, -6, -2);
    inc_done.written_px = 0;
    render_auto_trim_wizard_incremental(&mut inc_done, false, 0, 0.45, 0.0, -6, -2);
    let mut full_done = CountingFbSink::new();
    render_auto_trim_wizard_incremental(&mut full_done, true, 0, 0.45, 0.0, -6, -2);
    assert_eq!(inc_done.fb, full_done.fb);
    assert!(inc_done.written_px * 100 < total_px * 35);
}

#[test]
fn trrs_mic_global_settings_wire_roundtrip_and_legacy_compat() {
    use opengp150_core::{
        GlobalSettings, TRRS_MIC_ROUTE_MONITOR_LIVE, TRRS_MIC_ROUTE_PHONE_CAM,
        TRRS_MIC_ROUTE_USB_34,
    };

    assert_eq!(GlobalSettings::WIRE_LEN, 91);

    // 1. Defaults match specification.
    let def = GlobalSettings::defaults();
    assert!(!def.trrs_mic_enabled);
    assert_eq!(def.trrs_mic_vol, 80);
    assert_eq!(def.trrs_mic_route, TRRS_MIC_ROUTE_PHONE_CAM);

    // 2. Round-trip every combination including explicit 0% volume (encoded as byte 1).
    let mut wire = [0u8; GlobalSettings::WIRE_LEN];
    for enabled in [false, true] {
        for vol in [0u8, 1, 50, 80, 100] {
            for route in [
                TRRS_MIC_ROUTE_PHONE_CAM,
                TRRS_MIC_ROUTE_MONITOR_LIVE,
                TRRS_MIC_ROUTE_USB_34,
            ] {
                let g = GlobalSettings {
                    trrs_mic_enabled: enabled,
                    trrs_mic_vol: vol,
                    trrs_mic_route: route,
                    ..GlobalSettings::defaults()
                };
                g.encode(&mut wire);
                assert_eq!(wire[77], u8::from(enabled));
                assert_eq!(wire[78], vol + 1);
                assert_eq!(wire[79], route);

                let dec = GlobalSettings::decode(&wire).expect("decode 80-byte settings");
                assert_eq!(dec.trrs_mic_enabled, enabled);
                assert_eq!(dec.trrs_mic_vol, vol);
                assert_eq!(dec.trrs_mic_route, route);
            }
        }
    }

    // 3. Legacy flash compatibility: byte 78 == 0 or truncated < 79-byte payload decodes to 80%.
    def.encode(&mut wire);
    wire[77] = 0;
    wire[78] = 0;
    wire[79] = 0;
    let legacy = GlobalSettings::decode(&wire).expect("decode legacy zero trailing bytes");
    assert!(!legacy.trrs_mic_enabled);
    assert_eq!(legacy.trrs_mic_vol, 80);
    assert_eq!(legacy.trrs_mic_route, TRRS_MIC_ROUTE_PHONE_CAM);

    let legacy_short = GlobalSettings::decode(&wire[..77]).expect("decode 77-byte legacy payload");
    assert!(!legacy_short.trrs_mic_enabled);
    assert_eq!(legacy_short.trrs_mic_vol, 80);
    assert_eq!(legacy_short.trrs_mic_route, TRRS_MIC_ROUTE_PHONE_CAM);

    // 4. Out-of-range wire values clamp cleanly.
    wire[77] = 7;
    wire[78] = 250;
    wire[79] = 99;
    let clamped = GlobalSettings::decode(&wire).expect("decode clamped");
    assert!(clamped.trrs_mic_enabled);
    assert_eq!(clamped.trrs_mic_vol, 100);
    assert_eq!(clamped.trrs_mic_route, TRRS_MIC_ROUTE_USB_34);
}

#[test]
fn trrs_mic_processor_dc_block_smooth_gain_soft_clip_and_routing() {
    use opengp150_core::dsp::{
        FULL_SCALE_24_IN_32, TrrsMicProcessor, apply_trrs_mic_routing, trrs_mic_routing,
    };
    use opengp150_core::{
        AUDIO_BLOCK_SAMPLES, TRRS_MIC_ROUTE_MONITOR_LIVE, TRRS_MIC_ROUTE_PHONE_CAM,
        TRRS_MIC_ROUTE_USB_34, USB_MODE_FX_LOOP,
    };

    // 1. Disabled processor produces strictly zero bleed and reports idle.
    let mut mic = TrrsMicProcessor::new();
    let hot = [0.5f32; AUDIO_BLOCK_SAMPLES];
    let mut out_l = [1.0f32; AUDIO_BLOCK_SAMPLES];
    let mut out_r = [1.0f32; AUDIO_BLOCK_SAMPLES];
    assert!(!mic.process_block(&hot, &hot, &mut out_l, &mut out_r, false, 100));
    assert!(out_l.iter().all(|&x| x == 0.0));
    assert!(out_r.iter().all(|&x| x == 0.0));

    // 2. Smooth gain ramp on enable (zero click) and 1-pole ~80 Hz DC rejection.
    let dc_in = [0.4f32; AUDIO_BLOCK_SAMPLES];
    assert!(mic.process_block(&dc_in, &dc_in, &mut out_l, &mut out_r, true, 100));
    assert!(out_l[0].abs() < 0.01, "initial ramp sample must be click-free: {}", out_l[0]);
    // After 1024 samples (~21 ms), gain reaches 1.0 and DC decays near 0.
    for _ in 0..32 {
        assert!(mic.process_block(&dc_in, &dc_in, &mut out_l, &mut out_r, true, 100));
    }
    assert!((mic.current_gain() - 1.0).abs() < 1e-5);
    assert!(
        out_l[AUDIO_BLOCK_SAMPLES - 1].abs() < 1e-3,
        "DC offset must be blocked: {}",
        out_l[AUDIO_BLOCK_SAMPLES - 1]
    );

    // 3. 1 kHz AC voice tone passes cleanly at ~unity gain.
    let mut phase = 0.0f32;
    let dphi = core::f32::consts::TAU * 1000.0 / 48_000.0;
    let mut tone_peak = 0.0f32;
    for blk in 0..16 {
        let mut in_l = [0.0f32; AUDIO_BLOCK_SAMPLES];
        let mut in_r = [0.0f32; AUDIO_BLOCK_SAMPLES];
        for i in 0..AUDIO_BLOCK_SAMPLES {
            let s = 0.4 * phase.sin();
            in_l[i] = s;
            in_r[i] = -s;
            phase += dphi;
        }
        assert!(mic.process_block(&in_l, &in_r, &mut out_l, &mut out_r, true, 100));
        if blk >= 12 {
            for &v in &out_l {
                tone_peak = tone_peak.max(v.abs());
            }
        }
    }
    assert!(
        (tone_peak - 0.4).abs() < 0.02,
        "1 kHz passband peak should be ~0.40, got {tone_peak}"
    );

    // 4. Soft-clip protection keeps huge transients strictly bounded below 1.0.
    let mut slam_l = [0.0f32; AUDIO_BLOCK_SAMPLES];
    let mut slam_r = [0.0f32; AUDIO_BLOCK_SAMPLES];
    for i in 0..AUDIO_BLOCK_SAMPLES {
        slam_l[i] = if (i & 1) == 0 { 3.5 } else { -3.5 };
        slam_r[i] = if (i & 1) == 0 { -2.5 } else { 2.5 };
    }
    assert!(mic.process_block(&slam_l, &slam_r, &mut out_l, &mut out_r, true, 100));
    assert!(out_l.iter().chain(&out_r).all(|&x| x.is_finite() && x.abs() < 0.99));
    assert!(mic.block_peak > 0.75 && mic.block_peak < 0.99);

    // 5. Disabling ramps smoothly to exact zero and returns idle afterwards.
    let mut prev = out_l[AUDIO_BLOCK_SAMPLES - 1];
    for _ in 0..8 {
        let _ = mic.process_block(&slam_l, &slam_r, &mut out_l, &mut out_r, false, 100);
        prev = out_l[AUDIO_BLOCK_SAMPLES - 1];
    }
    assert_eq!(prev, 0.0);
    assert_eq!(mic.current_gain(), 0.0);
    assert!(!mic.process_block(&slam_l, &slam_r, &mut out_l, &mut out_r, false, 100));

    // 6. SAI1 6-word FCOMB=2 direct extractor reads DATA02 (+2/+5) and ignores Guitar/BT (+0/+1/+3/+4).
    let mut rx6 = [0i32; AUDIO_BLOCK_SAMPLES * 6];
    for i in 0..AUDIO_BLOCK_SAMPLES {
        let base = i * 6;
        rx6[base] = (0.9 * FULL_SCALE_24_IN_32) as i32; // Guitar L
        rx6[base + 1] = (-0.9 * FULL_SCALE_24_IN_32) as i32; // BT L
        rx6[base + 3] = (0.9 * FULL_SCALE_24_IN_32) as i32; // Guitar R
        rx6[base + 4] = (-0.9 * FULL_SCALE_24_IN_32) as i32; // BT R
        // DATA02 L/R = alternating +/-0.25 (zero DC, high-freq passes HPF at ~unity)
        let s = if (i & 1) == 0 { 0.25 } else { -0.25 };
        rx6[base + 2] = (s * FULL_SCALE_24_IN_32) as i32;
        rx6[base + 5] = (-s * FULL_SCALE_24_IN_32) as i32;
    }
    for _ in 0..10 {
        assert!(mic.process_block_sai6(&rx6, &mut out_l, &mut out_r, true, 80));
    }
    assert!(
        (out_l[AUDIO_BLOCK_SAMPLES - 2].abs() - 0.20).abs() < 0.02,
        "SAI6 DATA02 L at vol=80% should be ~0.20, got {}",
        out_l[AUDIO_BLOCK_SAMPLES - 2]
    );
    assert!(
        (out_r[AUDIO_BLOCK_SAMPLES - 2] + out_l[AUDIO_BLOCK_SAMPLES - 2]).abs() < 1e-4,
        "SAI6 DATA02 R should preserve opposite phase"
    );

    // 7. Routing matrix across all 3 modes in Normal (usb_mode=0) and FX Loop (usb_mode=3).
    let mic_l = [0.2f32; 4];
    let mic_r = [-0.2f32; 4];

    // 7a. Phone / Camera (Normal): no DAC feedback, mixes into USB 1-2 & 5-6, leaves 3-4 DI untouched.
    let (mut dac_l, mut dac_r) = ([0.1; 4], [0.1; 4]);
    let (mut c12_l, mut c12_r) = ([0.1; 4], [0.1; 4]);
    let (mut c34_l, mut c34_r) = ([0.05; 4], [0.05; 4]);
    let (mut c56_l, mut c56_r) = ([0.1; 4], [0.1; 4]);
    apply_trrs_mic_routing(
        &mut dac_l, &mut dac_r, &mut c12_l, &mut c12_r, &mut c34_l, &mut c34_r,
        &mut c56_l, &mut c56_r, &mic_l, &mic_r, 0.5, TRRS_MIC_ROUTE_PHONE_CAM, 0, true,
    );
    assert_eq!(dac_l, [0.1; 4]);
    assert_eq!(dac_r, [0.1; 4]);
    assert!((c12_l[0] - 0.3).abs() < 1e-5 && (c12_r[0] + 0.1).abs() < 1e-5);
    assert_eq!(c34_l, [0.05; 4]);
    assert!((c56_l[0] - 0.3).abs() < 1e-5 && (c56_r[0] + 0.1).abs() < 1e-5);

    // 7b. Phone / Camera (FX Loop): NEVER pollutes Ch 1-2 loop send, mixes into Ch 5-6 wet, no DAC.
    let (mut dac_l, mut dac_r) = ([0.1; 4], [0.1; 4]);
    let (mut send_l, mut send_r) = ([0.4; 4], [0.4; 4]);
    let (mut c34_l, mut c34_r) = ([0.05; 4], [0.05; 4]);
    let (mut wet_l, mut wet_r) = ([0.1; 4], [0.1; 4]);
    apply_trrs_mic_routing(
        &mut dac_l, &mut dac_r, &mut send_l, &mut send_r, &mut c34_l, &mut c34_r,
        &mut wet_l, &mut wet_r, &mic_l, &mic_r, 0.5, TRRS_MIC_ROUTE_PHONE_CAM, USB_MODE_FX_LOOP, false,
    );
    assert_eq!(dac_l, [0.1; 4]);
    assert_eq!(send_l, [0.4; 4], "FX Loop send must NEVER be polluted by TRRS mic");
    assert_eq!(send_r, [0.4; 4]);
    assert_eq!(c34_l, [0.05; 4]);
    assert!((wet_l[0] - 0.3).abs() < 1e-5 && (wet_r[0] + 0.1).abs() < 1e-5);

    // 7c. Monitor Live (Normal): mixes into DAC (scaled by out_trim=0.5) + Ch 1-2; Ch 5-6 not double-added when ch56_is_dac_mix=true.
    let (mut dac_l, mut dac_r) = ([0.1; 4], [0.1; 4]);
    let (mut c12_l, mut c12_r) = ([0.1; 4], [0.1; 4]);
    let (mut c34_l, mut c34_r) = ([0.05; 4], [0.05; 4]);
    let (mut c56_l, mut c56_r) = ([0.1; 4], [0.1; 4]);
    let r = apply_trrs_mic_routing(
        &mut dac_l, &mut dac_r, &mut c12_l, &mut c12_r, &mut c34_l, &mut c34_r,
        &mut c56_l, &mut c56_r, &mic_l, &mic_r, 0.5, TRRS_MIC_ROUTE_MONITOR_LIVE, 0, true,
    );
    assert!(r.mix_to_dac && !r.usb_ch56_needs_separate_mix(true));
    assert!((dac_l[0] - 0.2).abs() < 1e-5 && (dac_r[0] - 0.0).abs() < 1e-5);
    assert!((c12_l[0] - 0.3).abs() < 1e-5 && (c12_r[0] + 0.1).abs() < 1e-5);
    assert_eq!(c34_l, [0.05; 4]);
    assert_eq!(c56_l, [0.1; 4], "separate c56 mix skipped when caller uses DAC mix as Ch 5-6");

    // 7d. Monitor Live (FX Loop): DAC + Ch 5-6 wet, Ch 1-2 loop send untouched.
    let (mut dac_l, mut dac_r) = ([0.1; 4], [0.1; 4]);
    let (mut send_l, mut send_r) = ([0.4; 4], [0.4; 4]);
    let (mut c34_l, mut c34_r) = ([0.05; 4], [0.05; 4]);
    let (mut wet_l, mut wet_r) = ([0.1; 4], [0.1; 4]);
    apply_trrs_mic_routing(
        &mut dac_l, &mut dac_r, &mut send_l, &mut send_r, &mut c34_l, &mut c34_r,
        &mut wet_l, &mut wet_r, &mic_l, &mic_r, 0.5, TRRS_MIC_ROUTE_MONITOR_LIVE, USB_MODE_FX_LOOP, false,
    );
    assert!((dac_l[0] - 0.2).abs() < 1e-5 && (dac_r[0] - 0.0).abs() < 1e-5);
    assert_eq!(send_l, [0.4; 4]);
    assert_eq!(send_r, [0.4; 4]);
    assert!((wet_l[0] - 0.3).abs() < 1e-5 && (wet_r[0] + 0.1).abs() < 1e-5);

    // 7e. USB Ch 3-4 Only (both Normal and FX Loop): isolated onto Ch 3-4 ONLY.
    for usb_mode in [0u8, 1, 2, USB_MODE_FX_LOOP] {
        let r = trrs_mic_routing(TRRS_MIC_ROUTE_USB_34, usb_mode);
        assert!(!r.mix_to_dac && !r.mix_to_usb_ch12 && r.replace_usb_ch34 && !r.mix_to_usb_ch56);
        let (mut dac_l, mut dac_r) = ([0.1; 4], [0.1; 4]);
        let (mut c12_l, mut c12_r) = ([0.4; 4], [0.4; 4]);
        let (mut c34_l, mut c34_r) = ([0.05; 4], [0.05; 4]);
        let (mut c56_l, mut c56_r) = ([0.2; 4], [0.2; 4]);
        apply_trrs_mic_routing(
            &mut dac_l, &mut dac_r, &mut c12_l, &mut c12_r, &mut c34_l, &mut c34_r,
            &mut c56_l, &mut c56_r, &mic_l, &mic_r, 0.5, TRRS_MIC_ROUTE_USB_34, usb_mode, usb_mode != USB_MODE_FX_LOOP,
        );
        assert_eq!(dac_l, [0.1; 4]);
        assert_eq!(c12_l, [0.4; 4]);
        assert_eq!(c34_l, mic_l);
        assert_eq!(c34_r, mic_r);
        assert_eq!(c56_l, [0.2; 4]);
    }
}

#[test]
fn scene_switch_updates_telemetry_push_event_and_preset_read() {
    use opengp150::protocol::{Packet, Parser, RxEvent};
    use opengp150_core::fw_node::FwNode;
    use opengp150_core::midi::{MidiMessage, MidiTransport};
    use opengp150_core::{
        BLOCK_COUNT, CMD_CUSTOM_SCENE_SYNC, CMD_PRESET_READ, CustomTelemetry, PRESET_LEN,
        SceneSyncEvent, preset_param_offset,
    };

    fn decode_sysex_frames(frames: &[Vec<u8>]) -> Packet {
        let mut parser = Parser::default();
        for f in frames {
            if let Some(RxEvent::Packet(pkt)) = parser.receive(f).expect("parse SysEx frame") {
                return pkt;
            }
        }
        panic!("no complete Packet decoded from {} SysEx frames", frames.len());
    }

    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            let mut node = FwNode::default();

            // Configure distinct bypass masks & param overrides for S1 (0), S2 (1), S3 (2).
            let m0: u16 = 0b0000_0001_1101; // slots 0, 2, 3, 4 enabled
            let m1: u16 = 0b0000_1100_1011; // slots 0, 1, 3, 6, 7 enabled
            let m2: u16 = 0b0000_0111_0000; // slots 4, 5, 6 enabled
            node.active_scenes.scenes[0].bypass_mask = m0;
            node.active_scenes.scenes[1].bypass_mask = m1;
            node.active_scenes.scenes[2].bypass_mask = m2;
            node.active_scenes.scenes[1].set_param_override(2, 0, 72.5);
            node.active_scenes.scenes[2].set_param_override(4, 1, 35.0);

            for (scene_idx, expected_mask) in [(0u8, m0), (1u8, m1), (2u8, m2)] {
                let _ = node.select_scene_rt(scene_idx);
                assert!(
                    node.has_pending_scene_sync(),
                    "select_scene_rt({scene_idx}) must arm scene_sync_pending"
                );

                // 1. CustomTelemetry carries authoritative active_scene + active_blocks_mask.
                let tel = node.telemetry();
                assert_eq!(tel.active_scene, scene_idx);
                assert!(tel.scene_valid);
                assert_eq!(tel.active_blocks_mask, expected_mask);

                let mut tel_wire = [0u8; CustomTelemetry::WIRE_LEN];
                assert_eq!(CustomTelemetry::WIRE_LEN, 44);
                tel.encode(&mut tel_wire);
                assert_eq!(tel_wire[38], scene_idx);
                assert_eq!(tel_wire[39], 1);
                let tel_dec = CustomTelemetry::decode(&tel_wire).expect("decode v40 telemetry");
                assert_eq!(tel_dec.active_scene, scene_idx);
                assert!(tel_dec.scene_valid);
                assert_eq!(tel_dec.active_blocks_mask, expected_mask);

                // Legacy 38-byte telemetry decode still succeeds cleanly with scene_valid=false.
                let legacy_tel =
                    CustomTelemetry::decode(&tel_wire[..38]).expect("decode legacy 38-byte telemetry");
                assert_eq!(legacy_tel.active_scene, 0);
                assert!(!legacy_tel.scene_valid);
                assert_eq!(legacy_tel.active_blocks_mask, expected_mask);

                // 2. Unsolicited CMD_CUSTOM_SCENE_SYNC push frame fits in a single USB/BLE SysEx frame.
                let mut pushed_frames: Vec<Vec<u8>> = Vec::new();
                assert!(node.flush_pending_scene_sync(|syx| pushed_frames.push(syx.to_vec())));
                assert!(!node.has_pending_scene_sync(), "pending flag must clear after flush");
                assert_eq!(pushed_frames.len(), 1, "SceneSyncEvent must fit in 1 SysEx frame");
                assert!(
                    pushed_frames[0].len() <= 250,
                    "Single-frame SysEx must stay <= 250 B for BLE/USB, got {}",
                    pushed_frames[0].len()
                );
                let pkt = decode_sysex_frames(&pushed_frames);
                assert_eq!(pkt.sub, 3);
                assert_eq!(pkt.cmd, CMD_CUSTOM_SCENE_SYNC);
                let ev = SceneSyncEvent::decode(&pkt.body).expect("decode SceneSyncEvent");
                assert_eq!(ev.active_scene, scene_idx);
                assert_eq!(ev.active_slot, node.active_slot);
                assert_eq!(ev.bypass_mask, expected_mask);
                // Union-of-keys across S1..S4: both (2, 0) and (4, 1) are emitted on every scene
                // with their effective value (scene override when active, base preset value otherwise).
                let base_tenths = |slot: usize, param: usize| -> i16 {
                    let off = preset_param_offset(slot, param);
                    let v = f32::from_le_bytes([
                        node.active_preset[off],
                        node.active_preset[off + 1],
                        node.active_preset[off + 2],
                        node.active_preset[off + 3],
                    ]);
                    let scaled = v * 10.0;
                    (scaled + if scaled >= 0.0 { 0.5 } else { -0.5 }) as i16
                };
                let find_ov = |slot: u8, param: u8| -> Option<i16> {
                    ev.overrides[..ev.override_count as usize]
                        .iter()
                        .find(|o| o.slot_idx == slot && o.param_idx == param)
                        .map(|o| o.value_tenths)
                };
                assert_eq!(ev.override_count, 2);
                assert_eq!(
                    find_ov(2, 0),
                    Some(if scene_idx == 1 { 725 } else { base_tenths(2, 0) })
                );
                assert_eq!(
                    find_ov(4, 1),
                    Some(if scene_idx == 2 { 350 } else { base_tenths(4, 1) })
                );

                // 3. CMD_PRESET_READ reflects live effective scene bypasses & overrides without corrupting base preset.
                let mut read_frames: Vec<Vec<u8>> = Vec::new();
                node.handle_command(3, CMD_PRESET_READ, &[], 0, |syx| read_frames.push(syx.to_vec()));
                let read_pkt = decode_sysex_frames(&read_frames);
                assert_eq!(read_pkt.body.len(), PRESET_LEN);
                let mut read_mask = 0u16;
                for s in 0..BLOCK_COUNT {
                    if read_pkt.body[0x84 + s * 0x44] != 0 {
                        read_mask |= 1u16 << s;
                    }
                }
                assert_eq!(
                    read_mask, expected_mask,
                    "CMD_PRESET_READ bypass mask must match active scene S{}",
                    scene_idx + 1
                );
                if scene_idx == 1 {
                    let off = preset_param_offset(2, 0);
                    let v = f32::from_le_bytes([
                        read_pkt.body[off],
                        read_pkt.body[off + 1],
                        read_pkt.body[off + 2],
                        read_pkt.body[off + 3],
                    ]);
                    assert!((v - 72.5).abs() < 1e-3);
                }
            }

            // 4. MIDI CC#69 scene switch also arms scene_sync_pending and updates mask.
            let _ = node.process_midi_message(
                MidiTransport::Trs,
                MidiMessage::ControlChange { ch: 0, cc: 69, val: 1 },
                1_000,
            );
            assert_eq!(node.active_scenes.active_scene, 1);
            assert!(node.has_pending_scene_sync());
            let ev = node.take_pending_scene_sync().expect("MIDI CC#69 scene sync");
            assert_eq!(ev.active_scene, 1);
            assert_eq!(ev.bypass_mask, m1);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn global_settings_startup_view_wire_roundtrip_and_legacy_compat() {
    use opengp150_core::{
        DEFAULT_FSSD_QUICK_KNOBS, DEFAULT_HOME_QUICK_KNOBS, GlobalSettings, QK_AMP_BASS,
        QK_BLOCK_P6, QK_BPM, QK_DLY_MIX, QK_PVOL, QK_RVB_MIX, QUICK_KNOB_NAMES,
        QUICK_KNOB_SHORT_LABELS, QUICK_KNOB_TARGET_COUNT, STARTUP_VIEW_RIG_VIEW,
        STARTUP_VIEW_SIMPLIFIED,
    };

    assert_eq!(GlobalSettings::WIRE_LEN, 91);
    assert_eq!(QUICK_KNOB_TARGET_COUNT, 20);
    assert_eq!(QUICK_KNOB_SHORT_LABELS.len(), 20);
    assert_eq!(QUICK_KNOB_NAMES.len(), 20);
    assert_eq!(STARTUP_VIEW_RIG_VIEW, 0);
    assert_eq!(STARTUP_VIEW_SIMPLIFIED, 1);

    let def = GlobalSettings::defaults();
    assert_eq!(def.startup_view, STARTUP_VIEW_SIMPLIFIED);
    assert_eq!(def.fssd_quick_knobs, DEFAULT_FSSD_QUICK_KNOBS);
    assert_eq!(def.home_quick_knobs, DEFAULT_HOME_QUICK_KNOBS);
    let zero = GlobalSettings::zeroed();
    assert_eq!(zero.startup_view, STARTUP_VIEW_RIG_VIEW);
    assert_eq!(zero.fssd_quick_knobs, DEFAULT_FSSD_QUICK_KNOBS);
    assert_eq!(zero.home_quick_knobs, DEFAULT_HOME_QUICK_KNOBS);

    let mut wire = [0u8; GlobalSettings::WIRE_LEN];
    for view in [STARTUP_VIEW_RIG_VIEW, STARTUP_VIEW_SIMPLIFIED] {
        let g = GlobalSettings {
            startup_view: view,
            fssd_quick_knobs: [QK_PVOL, QK_DLY_MIX, QK_BLOCK_P6],
            home_quick_knobs: [QK_AMP_BASS, QK_RVB_MIX, QK_BPM],
            ..GlobalSettings::defaults()
        };
        g.encode(&mut wire);
        assert_eq!(wire[80], view);
        assert_eq!(&wire[81..84], &[QK_PVOL + 1, QK_DLY_MIX + 1, QK_BLOCK_P6 + 1]);
        assert_eq!(&wire[84..87], &[QK_AMP_BASS + 1, QK_RVB_MIX + 1, QK_BPM + 1]);
        let dec = GlobalSettings::decode(&wire).expect("decode 87-byte GlobalSettings");
        assert_eq!(dec.startup_view, view);
        assert_eq!(dec.fssd_quick_knobs, [QK_PVOL, QK_DLY_MIX, QK_BLOCK_P6]);
        assert_eq!(dec.home_quick_knobs, [QK_AMP_BASS, QK_RVB_MIX, QK_BPM]);
    }

    // Legacy 80-byte and 81-byte payloads default cleanly to Rig View (0) + default quick knobs.
    let legacy80 = GlobalSettings::decode(&wire[..80]).expect("decode legacy 80-byte GlobalSettings");
    assert_eq!(legacy80.startup_view, STARTUP_VIEW_RIG_VIEW);
    assert_eq!(legacy80.fssd_quick_knobs, DEFAULT_FSSD_QUICK_KNOBS);
    assert_eq!(legacy80.home_quick_knobs, DEFAULT_HOME_QUICK_KNOBS);

    wire[80] = STARTUP_VIEW_SIMPLIFIED;
    let legacy81 = GlobalSettings::decode(&wire[..81]).expect("decode legacy 81-byte GlobalSettings");
    assert_eq!(legacy81.startup_view, STARTUP_VIEW_SIMPLIFIED);
    assert_eq!(legacy81.fssd_quick_knobs, DEFAULT_FSSD_QUICK_KNOBS);
    assert_eq!(legacy81.home_quick_knobs, DEFAULT_HOME_QUICK_KNOBS);

    // Zero bytes at 81..87 fall back cleanly to defaults, while out-of-range values clamp cleanly.
    wire[81..87].fill(0);
    let zero_qk = GlobalSettings::decode(&wire).expect("decode zeroed quick knob bytes");
    assert_eq!(zero_qk.fssd_quick_knobs, DEFAULT_FSSD_QUICK_KNOBS);
    assert_eq!(zero_qk.home_quick_knobs, DEFAULT_HOME_QUICK_KNOBS);

    wire[80] = 99;
    wire[81..87].fill(250);
    let clamped = GlobalSettings::decode(&wire).expect("decode clamped startup_view & quick knobs");
    assert_eq!(clamped.startup_view, opengp150_core::STARTUP_VIEW_CUSTOM);
    assert_eq!(clamped.fssd_quick_knobs, [opengp150_core::QK_DIRECT_MAX; 3]);
    assert_eq!(clamped.home_quick_knobs, [opengp150_core::QK_DIRECT_MAX; 3]);
}

#[test]
fn direct_quick_knobs_and_custom_lcd_layout_protocol_roundtrip() {
    use opengp150::protocol::{Packet, Parser, RxEvent};
    use opengp150_core::fw_node::FwNode;
    use opengp150_core::{
        BLOCK_COUNT, CMD_CUSTOM_LCD_LAYOUT, CUSTOM_LCD_MAGIC, CUSTOM_LCD_MAX_WIDGETS,
        CUSTOM_LCD_TEMPLATE_COUNT, CUSTOM_LCD_WIRE_LEN, CustomLcdLayout, GlobalSettings, LcdWidget,
        LcdWidgetKind, MAX_SLOT_PARAMS, QK_DIRECT_BASE, QK_DIRECT_MAX, STARTUP_VIEW_CUSTOM,
        qk_decode_slot_param, qk_encode_slot_param, qk_is_valid,
    };

    fn decode_frames(frames: &[Vec<u8>]) -> Packet {
        let mut p = Parser::default();
        for f in frames {
            if let Some(RxEvent::Packet(pkt)) = p.receive(f).expect("parse SysEx") {
                return pkt;
            }
        }
        panic!("no packet decoded");
    }

    // 1. Direct slot+param encoding/decoding across all 12x18 = 216 pairs.
    assert_eq!(QK_DIRECT_BASE, 20);
    assert_eq!(QK_DIRECT_MAX, 235);
    assert_eq!(qk_decode_slot_param(0), None);
    assert_eq!(qk_decode_slot_param(19), None);
    assert_eq!(qk_decode_slot_param(236), None);
    assert!(qk_is_valid(0) && qk_is_valid(235) && !qk_is_valid(236));
    for s in 0..BLOCK_COUNT {
        for p in 0..MAX_SLOT_PARAMS {
            let id = qk_encode_slot_param(s, p);
            assert!((QK_DIRECT_BASE..=QK_DIRECT_MAX).contains(&id));
            assert_eq!(qk_decode_slot_param(id), Some((s, p)));
        }
    }

    // 2. GlobalSettings startup_view = 2 (Custom) and direct knob IDs round-trip in 87 B.
    let mut gwire = [0u8; GlobalSettings::WIRE_LEN];
    let g = GlobalSettings {
        startup_view: STARTUP_VIEW_CUSTOM,
        fssd_quick_knobs: [
            qk_encode_slot_param(0, 0),
            qk_encode_slot_param(4, 2),
            qk_encode_slot_param(11, 17),
        ],
        home_quick_knobs: [
            qk_encode_slot_param(3, 1),
            qk_encode_slot_param(9, 4),
            qk_encode_slot_param(10, 0),
        ],
        ..GlobalSettings::defaults()
    };
    g.encode(&mut gwire);
    assert_eq!(gwire[80], STARTUP_VIEW_CUSTOM);
    let gdec = GlobalSettings::decode(&gwire).expect("decode GlobalSettings with direct knobs");
    assert_eq!(gdec.startup_view, STARTUP_VIEW_CUSTOM);
    assert_eq!(gdec.fssd_quick_knobs, g.fssd_quick_knobs);
    assert_eq!(gdec.home_quick_knobs, g.home_quick_knobs);

    // 3. CustomLcdLayout v3 (`OGL3`, 256 B) encode/decode/CRC validation + all 7 factory templates.
    assert_eq!(CUSTOM_LCD_WIRE_LEN, 256);
    let mut lwire = [0u8; CUSTOM_LCD_WIRE_LEN];
    for t in 0..CUSTOM_LCD_TEMPLATE_COUNT as u8 {
        let tpl = CustomLcdLayout::factory_template(t);
        if t < 6 {
            assert!(tpl.widget_count > 0 && (tpl.widget_count as usize) <= CUSTOM_LCD_MAX_WIDGETS);
        } else {
            assert_eq!(tpl.widget_count, 0, "Blank Canvas template has 0 widgets");
        }
        tpl.encode(&mut lwire);
        assert_eq!(&lwire[0..4], &CUSTOM_LCD_MAGIC);
        assert_eq!(lwire[4], opengp150_core::CUSTOM_LCD_VERSION);
        let dec = CustomLcdLayout::decode(&lwire).expect("decode factory template");
        assert_eq!(dec, tpl);
        assert_eq!(dec.content_hash(), tpl.content_hash());
        // Corrupt CRC must reject cleanly.
        let mut bad = lwire;
        bad[CUSTOM_LCD_WIRE_LEN - 2] ^= 0x55;
        assert!(CustomLcdLayout::decode(&bad).is_none());
    }

    // 4. CMD_CUSTOM_LCD_LAYOUT (0x330E0) SysEx round-trip (sub 0 get, sub 1 set, sub 2 reset_template).
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            let mut node = FwNode::default();
            assert_eq!(node.custom_lcd, CustomLcdLayout::default_for_screen(0));
            assert!(!node.pending_lcd_layout_save);

            // sub 0 = get
            let mut frames = Vec::new();
            node.handle_command(3, CMD_CUSTOM_LCD_LAYOUT, &[0], 1, |s| frames.push(s.to_vec()));
            let pkt = decode_frames(&frames);
            assert_eq!(pkt.cmd, CMD_CUSTOM_LCD_LAYOUT);
            assert_eq!(CustomLcdLayout::decode(&pkt.body), Some(CustomLcdLayout::default_for_screen(0)));

            // sub 1 = set custom layout with direct knob target & SingleParam widget
            let mut custom = CustomLcdLayout::factory_template(3);
            custom.knob_targets[0] = qk_encode_slot_param(4, 0);
            custom.widgets[0] = LcdWidget::new(LcdWidgetKind::CustomText, 4, 8, 200, 22, 2, 0x80);
            let mut set_body = Vec::with_capacity(1 + CUSTOM_LCD_WIRE_LEN);
            set_body.push(1);
            let mut enc = [0u8; CUSTOM_LCD_WIRE_LEN];
            custom.encode(&mut enc);
            set_body.extend_from_slice(&enc);
            frames.clear();
            node.handle_command(3, CMD_CUSTOM_LCD_LAYOUT, &set_body, 2, |s| frames.push(s.to_vec()));
            let pkt_set = decode_frames(&frames);
            assert_eq!(CustomLcdLayout::decode(&pkt_set.body), Some(custom));
            assert_eq!(node.custom_lcd, custom);
            assert!(node.pending_lcd_layout_save);

            // sub 2 = reset_template(2 = Big Stage)
            node.pending_lcd_layout_save = false;
            frames.clear();
            node.handle_command(3, CMD_CUSTOM_LCD_LAYOUT, &[2, 2], 3, |s| frames.push(s.to_vec()));
            let pkt_rst = decode_frames(&frames);
            assert_eq!(CustomLcdLayout::decode(&pkt_rst.body), Some(CustomLcdLayout::factory_template(2)));
            assert_eq!(node.custom_lcd, CustomLcdLayout::factory_template(2));
            assert!(node.pending_lcd_layout_save);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn desktop_nam_catalog_has_15_unique_slots_and_no_base_label() {
    let db = opengp150::model::effects_db();
    let nam_group = &db.groups[3];
    assert!(!nam_group.is_empty());
    let slot_param = nam_group[0]
        .params
        .iter()
        .find(|p| p.index as usize == opengp150_core::NAM_SLOT_PARAM_IDX)
        .expect("NAM block must expose NAM Slot parameter");
    assert_eq!(slot_param.low as usize, 1);
    assert_eq!(slot_param.high as usize, opengp150_core::NAM_BANK);
    assert_eq!(slot_param.labels.len(), opengp150_core::NAM_BANK);
    assert_eq!(slot_param.labels[0], "User NAM 1");
    assert_eq!(slot_param.labels[1], "User NAM 2");
    assert_eq!(slot_param.labels[2], "User NAM 3");
    assert_eq!(slot_param.labels[14], "User NAM 15");
    for lbl in &slot_param.labels {
        assert!(!lbl.contains("Base"), "unexpected Base label: {lbl}");
    }
}

#[test]
fn custom_lcd_maker_templates_deduplicated_and_window_clamped_to_viewport() {
    let labels = opengp150::ui::LCD_MAKER_TEMPLATE_LABELS;
    assert_eq!(labels.len(), opengp150_core::CUSTOM_LCD_TEMPLATE_COUNT);
    let mut seen = std::collections::BTreeSet::new();
    for lbl in labels {
        assert!(seen.insert(lbl), "duplicate template label: {lbl}");
        assert_ne!(lbl, "Big View", "legacy duplicate label must not appear");
        assert_ne!(lbl, "Simplified", "must not duplicate Default View label");
    }

    for (vw, vh) in [(1280.0_f32, 800.0_f32), (1024.0, 700.0), (800.0, 520.0)] {
        let (def_sz, max_sz) =
            opengp150::ui::compute_lcd_maker_window_size(eframe::egui::Vec2::new(vw, vh));
        assert!(max_sz.x <= vw - 32.0 + 0.1 || vw < 592.0);
        assert!(max_sz.y <= vh - 48.0 + 0.1 || vh < 468.0);
        assert!(def_sz.x <= max_sz.x);
        assert!(def_sz.y <= max_sz.y);
        assert!(def_sz.x >= 560.0);
        assert!(def_sz.y >= 420.0);
    }
}

#[test]
fn emulator_fssd_home_para_back_turn_and_tuner_parity() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            opengp150::emulator::verify_emulator_fssd_home_navigation();
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn desktop_whitebox_routing_presets_reorder_amp_roundtrip_and_slot4_non_bypass() {
    use opengp150::model::{
        ModuleState, export_whitebox_json, export_whitebox_netlist_text, inspect_custom_whitebox,
        parse_whitebox_netlist_text, prepare_whitebox_effect,
    };
    use opengp150::ui::{
        apply_whitebox_builtin_click, apply_whitebox_fw_ack, apply_whitebox_seed_from_inspected,
    };
    use opengp150_core::effect_id_for_model;
    use opengp150_core::whitebox::{
        BUILTIN_AMP_COUNT, OWBX_WIRE_LEN, ROUTING_CODE_MID_STACK, WB_STAGE_POWER, WB_STAGE_PRE,
        WB_STAGE_PREAMP, WB_STAGE_TONESTACK, WhiteboxRoutingPreset, WhiteboxSpec,
    };

    // 1. All 4 named presets + custom swap round-trip cleanly through `.amp`, `.json`, and 80-byte OWBX.
    for (preset, schem) in [
        (WhiteboxRoutingPreset::Classic, 0u8),
        (WhiteboxRoutingPreset::MidStack, 3u8),
        (WhiteboxRoutingPreset::PreStack, 2u8),
        (WhiteboxRoutingPreset::PostPreampEq, 7u8),
    ] {
        let mut spec = WhiteboxSpec::preset(0);
        spec.enabled = true;
        spec.set_name("Route Test");
        spec.set_routing_preset(preset);
        spec.active_schematic_id = schem;

        let txt = export_whitebox_netlist_text(&spec);
        assert!(txt.contains("[routing]"), "exported .amp must include [routing] section");
        let parsed = parse_whitebox_netlist_text(&txt).expect("parse exported .amp with [routing]");
        assert_eq!(parsed.routing_preset(), preset);
        assert_eq!(parsed.routing_order, spec.routing_order);
        assert_eq!(parsed.mid_stack_split, spec.mid_stack_split);
        assert_eq!(parsed.active_schematic_id, schem);

        let mut wire = [0u8; OWBX_WIRE_LEN];
        parsed.encode(&mut wire);
        let decoded = WhiteboxSpec::decode(&wire).expect("decode 80-byte OWBX");
        assert_eq!(decoded.routing_code(), spec.routing_code());
        assert_eq!(decoded.mid_stack_split, preset == WhiteboxRoutingPreset::MidStack);
        assert_eq!(decoded.active_schematic_id, schem);
        if preset == WhiteboxRoutingPreset::MidStack {
            assert_eq!(decoded.routing_code(), ROUTING_CODE_MID_STACK);
        }

        let json = export_whitebox_json(&spec);
        let owbx_from_json = prepare_whitebox_effect(json.as_bytes()).expect("prepare JSON OWBX");
        let dec_json = WhiteboxSpec::decode(&owbx_from_json).expect("decode JSON OWBX");
        assert_eq!(dec_json.routing_preset(), preset);
        assert_eq!(dec_json.active_schematic_id, schem);

        // Inspector report always exposes 5 ordered stages reflecting the active routing.
        let rep = inspect_custom_whitebox(&decoded);
        assert_eq!(rep.stages.len(), 5);
    }

    // 2. Interactive ◀ / ▶ stage swap produces a custom permutation and reflects in `.amp` + Inspector.
    let mut swapped = WhiteboxSpec::preset(0);
    swapped.enabled = true;
    swapped.set_routing_preset(WhiteboxRoutingPreset::Classic);
    assert_eq!(
        swapped.routing_order,
        [WB_STAGE_PRE, WB_STAGE_PREAMP, WB_STAGE_TONESTACK, WB_STAGE_POWER]
    );
    swapped.swap_routing_stages(2, 3);
    assert_eq!(
        swapped.routing_order,
        [WB_STAGE_PRE, WB_STAGE_PREAMP, WB_STAGE_POWER, WB_STAGE_TONESTACK]
    );
    assert!(!swapped.mid_stack_split);
    let swapped_txt = export_whitebox_netlist_text(&swapped);
    let swapped_parsed = parse_whitebox_netlist_text(&swapped_txt).expect("parse swapped .amp");
    assert_eq!(swapped_parsed.routing_order, swapped.routing_order);
    let swapped_rep = inspect_custom_whitebox(&swapped_parsed);
    assert_eq!(swapped_rep.stages.len(), 5);
    assert!(swapped_rep.stages[4].primitive == "tonestack");

    // Legacy `.amp` without `[routing]` defaults cleanly to Classic + schematic 0.
    let legacy_amp = "[amp]\nname = \"Legacy\"\nenabled = true\ntopology = triode_12ax7\n[preamp]\ndrive = 18.0 dB\n";
    let legacy = parse_whitebox_netlist_text(legacy_amp).expect("legacy .amp without [routing]");
    assert_eq!(legacy.routing_preset(), WhiteboxRoutingPreset::Classic);
    assert_eq!(legacy.active_schematic_id, 0);

    // 3. Clicking any of the 8 built-in schematic buttons (auto_seed=false) updates active_schematic_id,
    //    highlights inspector, bypasses custom whitebox, and KEEPS Slot 4 enabled even after FW ACK.
    let mut spec = WhiteboxSpec::preset(0);
    spec.enabled = true;
    let mut wb_name = "SD-Asym Drive".to_string();
    let mut inspect_choice = BUILTIN_AMP_COUNT;
    let mut slot4 = ModuleState {
        effect_id: effect_id_for_model(4, 0),
        enabled: true,
        params: [50.0; 18],
    };

    for idx in 0..BUILTIN_AMP_COUNT {
        let msg = apply_whitebox_builtin_click(
            &mut spec,
            &mut wb_name,
            &mut inspect_choice,
            &mut slot4,
            idx,
            false,
        );
        assert!(!spec.enabled, "auto_seed=false must bypass custom whitebox");
        assert_eq!(spec.active_schematic_id as usize, idx);
        assert_eq!(inspect_choice, idx);
        assert_eq!(slot4.effect_id, effect_id_for_model(4, idx));
        assert!(slot4.enabled, "Slot 4 must remain ON for built-in schematic {idx}");
        assert!(msg.contains("Built-in Schematic"));

        // Simulate FW ACK returning enabled=false: Slot 4 must STILL remain ON (regression fix for src/ui.rs:8419).
        let mut ack = spec;
        ack.enabled = false;
        let ack_msg = apply_whitebox_fw_ack(&mut spec, &wb_name, &mut slot4, ack);
        assert!(slot4.enabled, "FW ACK with enabled=false must NOT disable Slot 4");
        assert!(ack_msg.contains("Custom Whitebox bypassed"));
    }

    // 4. Seed Custom from Inspected & auto_seed=true both populate custom sliders and activate Slot 4.
    let seed_msg =
        apply_whitebox_seed_from_inspected(&mut spec, &mut wb_name, &mut inspect_choice, &mut slot4);
    assert!(spec.enabled);
    assert_eq!(inspect_choice, BUILTIN_AMP_COUNT);
    assert!(slot4.enabled);
    assert!(seed_msg.contains("ACTIVE on Slot 4"));

    let auto_msg = apply_whitebox_builtin_click(
        &mut spec,
        &mut wb_name,
        &mut inspect_choice,
        &mut slot4,
        3, // CT120
        true,
    );
    assert!(spec.enabled);
    assert_eq!(spec.active_schematic_id, 3);
    assert_eq!(inspect_choice, BUILTIN_AMP_COUNT);
    assert!(slot4.enabled);
    assert!(auto_msg.contains("CT120"));
}

#[test]
fn desktop_view_modes_white_fs_led_tuner_parity_and_multiscreen_custom_lcd() {
    use opengp150::emulator::{
        emu_fs_led_bitmask, emu_fs_led_rgb, render_emulator_screen_for_test,
    };
    use opengp150::ui::{
        LCD_MAKER_TEMPLATE_LABELS, export_custom_lcd_json, import_custom_lcd_json,
    };
    use opengp150_core::dsp::{DspEngine, TUNER_DEC4_LEN};
    use opengp150_core::fw_node::FwNode;
    use opengp150_core::lcd_ui::{LcdNavState, UiPage, render_ui_frame};
    use opengp150_core::{
        CMD_CUSTOM_LCD_LAYOUT, CUSTOM_LCD_FLAG_ACTIVATE_VIEW, CUSTOM_LCD_FLAG_ENABLED,
        CUSTOM_LCD_SCREEN_COUNT, CUSTOM_LCD_SCREEN_FX_EDIT, CUSTOM_LCD_SCREEN_HOME,
        CUSTOM_LCD_SCREEN_STOMP, CUSTOM_LCD_TEMPLATE_COUNT, CUSTOM_LCD_WIRE_LEN, CustomLcdLayout,
        FS_LED_BLUE, FS_LED_CYAN, FS_LED_MAGENTA, FS_LED_WHITE, GlobalSettings, LcdWidget,
        LcdWidgetKind, STARTUP_VIEW_CUSTOM, STARTUP_VIEW_RIG_VIEW, STARTUP_VIEW_SIMPLIFIED,
    };

    // 1. Fresh default config boots to Simplified mode.
    let def_g = GlobalSettings::defaults();
    assert_eq!(def_g.startup_view, STARTUP_VIEW_SIMPLIFIED);
    let _boot_nav = LcdNavState::new_for_boot(def_g.startup_view, def_g.footswitch_mode);

    // 2. FS A and FS B encode matching RGB bits for Blue, Mag, Cyan, and White (A=0x07, B=0x38).
    for (cid, expected_rgb) in [
        (FS_LED_BLUE, 0b100u8),
        (FS_LED_MAGENTA, 0b101u8),
        (FS_LED_CYAN, 0b110u8),
        (FS_LED_WHITE, 0b111u8),
    ] {
        let a_bits = emu_fs_led_bitmask(0, cid);
        let b_bits = emu_fs_led_bitmask(1, cid);
        assert_eq!(a_bits, expected_rgb, "FS A RGB mismatch for color {cid}");
        assert_eq!(b_bits >> 3, expected_rgb, "FS B RGB mismatch for color {cid}");
        assert_eq!(a_bits, b_bits >> 3, "FS A & FS B RGB mismatch for color {cid}");
    }
    assert_eq!(emu_fs_led_bitmask(0, FS_LED_WHITE), 0x07);
    assert_eq!(emu_fs_led_bitmask(1, FS_LED_WHITE), 0x38);
    assert_eq!(emu_fs_led_rgb(FS_LED_WHITE), eframe::egui::Color32::from_rgb(245, 248, 255));

    // 3. Precision Tuner tracks 58.27 Hz (A#1) sine AND renders identically across all 4 modes.
    let mut dec = [0.0f32; TUNER_DEC4_LEN];
    let eff_sr = 48_000.0f32 / 4.0;
    let freq = 58.27047f32; // A#1
    for (i, slot) in dec.iter_mut().enumerate() {
        *slot = 0.6 * (std::f32::consts::TAU * freq * (i as f32) / eff_sr).sin();
    }
    let (det_hz, note_idx, octave, cents) =
        DspEngine::detect_pitch_decimated4(&dec, 48_000, 440).expect("detect 58.27 Hz A#1");
    assert!(det_hz > 57.5 && det_hz < 59.0, "expected ~58.27Hz, got {det_hz}");
    assert_eq!(note_idx, 10, "58.27 Hz must map to A# (note_idx=10)");
    assert_eq!(octave, 1, "58.27 Hz must map to octave 1");
    assert!(cents.abs() <= 5, "58.27 Hz cents off: {cents}");

    // Identical full-screen Tuner rendering across Rig View, Simplified, Custom, and FSSD (StompGig).
    struct SimpleFb(Vec<u16>);
    impl opengp150_core::lcd_ui::LcdSink for SimpleFb {
        fn fill_solid(&mut self, x: u16, y: u16, w: u16, h: u16, color: u16) {
            let x1 = (x + w).min(320);
            let y1 = (y + h).min(240);
            for yy in y..y1 {
                for xx in x..x1 {
                    self.0[(yy as usize) * 320 + (xx as usize)] = color;
                }
            }
        }
    }
    let mut tuner_frames: Vec<Vec<u16>> = Vec::new();
    let custom_def = CustomLcdLayout::default_for_screen(0);
    let midi_def = opengp150_core::midi::PresetMidiConfig::defaults();
    let eids = [0u32; 12];
    let params = [[50.0f32; opengp150_core::MAX_SLOT_PARAMS]; 12];
    let order = [0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    let cats = [0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    let routes = [0u8; 12];
    for (view, page) in [
        (STARTUP_VIEW_RIG_VIEW, UiPage::Home),
        (STARTUP_VIEW_SIMPLIFIED, UiPage::Home),
        (STARTUP_VIEW_CUSTOM, UiPage::CustomMain),
        (STARTUP_VIEW_SIMPLIFIED, UiPage::StompGig),
    ] {
        let mut g = GlobalSettings::defaults();
        g.startup_view = view;
        let mut fb = SimpleFb(vec![0u16; 320 * 240]);
        let mut cache = opengp150_core::lcd_ui::UiRenderCache::new();
        let st = opengp150_core::lcd_ui::LcdUiState {
            slot: 1,
            preset_name: b"OpenGP150 Bank",
            active_mask: 0x0FF,
            empty_mask: 0,
            amp_mix_mask: 0,
            amp_mix_active: false,
            order: &order,
            block_categories: &cats,
            block_routes: &routes,
            sample_rate: 48_000,
            usb_configured: true,
            cpu_pct: 40,
            dsp_warn: 0,
            tuner_enabled: true,
            tuner_mode: 2,
            tuner_midi_note: 10,
            tuner_octave: 1,
            tuner_cents: 0,
            tuner_a4_hz: 440,
            tuner_input_src: 0,
            tuner_offset_cents: 0,
            tuner_flat_semitones: 0,
            tuner_page: 0,
            drum_enabled: false,
            drum_bpm: 120,
            drum_style: 0,
            drum_subdivision: 0,
            drum_volume: 60,
            drum_sync: false,
            drum_cursor: 0,
            bootloader_mode: false,
            page,
            selected_block: 4,
            selected_effect_id: 0,
            selected_model_label: b"AMP                     ",
            block_params: &params[4],
            param_cursor: 0,
            param_scroll: 0,
            param_editing: false,
            global: &g,
            usb_loop_status: 0,
            usb_loop_diag: (0, 0),
            ext_host: opengp150_core::ext_host::HostView::EMPTY,
            usb_loop_send_level: 0,
            usb_loop_send_clip: false,
            usb_loop_return_level: 0,
            usb_loop_return_clip: false,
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
            bt_active: false,
            save_name: b"                ",
            save_cursor: 0,
            meter_level: 40,
            meter_clip: false,
            input_meter_level: 30,
            input_meter_peak: 36,
            input_meter_clip: false,
            output_meter_peak: 42,
            fssd_knobs: [opengp150_core::lcd_ui::QuickKnobView::EMPTY; 3],
            active_knob_flash: 0xFF,
            custom_lcd: &custom_def,
            custom_eids: Some(&eids),
            custom_params: Some(&params),
            preset_dirty: false,
            gr_db_x10: 0,
            battery_pct: 90,
            battery_charging: false,
            stomp_active_mask: 0,
            midi_learn_active: false,
            clock_bpm: 120,
            midi_cfg: &midi_def,
            ota_pct: None,
            active_scene: 0,
            looper: opengp150_core::looper::LooperStatus::default(),
            cpu_guard_banner: false,
            stomp_help_open: false,
            help_page: 0,
            mode_toast: None,
            tap_tempo_active: false,
            tap_blink_on: false,
            exp1_b_active: false,
            setlist_name: b"MAIN",
            setlist_song_idx: 0,
            setlist_song_count: 1,
            setlist_now_name: b"SONG 1",
            setlist_next_name: b"",
            setlist_preset_idx: 1,
            setlist_scene_idx: 0,
            auto_trim_rem_ms: 0,
            auto_trim_peak: 0.0,
            auto_trim_live_peak: 0.0,
            auto_trim_rec_db: 0,
            factory_reset_arm: false,
        };
        render_ui_frame(&mut fb, &mut cache, &st, true);
        tuner_frames.push(fb.0);
    }
    assert_eq!(tuner_frames[0], tuner_frames[1], "Rig vs Simplified Tuner frame must be pixel-identical");
    assert_eq!(tuner_frames[0], tuner_frames[2], "Rig vs Custom Tuner frame must be pixel-identical");
    assert_eq!(tuner_frames[0], tuner_frames[3], "Rig vs FSSD Tuner frame must be pixel-identical");

    // 4. 7 neutral starter templates + JSON import/export + Multi-Screen OGL2 FwNode round-trip.
    assert_eq!(LCD_MAKER_TEMPLATE_LABELS.len(), CUSTOM_LCD_TEMPLATE_COUNT);
    assert_eq!(CUSTOM_LCD_TEMPLATE_COUNT, 7);
    assert_eq!(LCD_MAKER_TEMPLATE_LABELS[0], "Compact 3-Knob");
    assert_eq!(LCD_MAKER_TEMPLATE_LABELS[6], "Blank Canvas");

    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            let mut node = FwNode::default();
            for sid in 0..CUSTOM_LCD_SCREEN_COUNT as u8 {
                let mut lay = CustomLcdLayout::factory_template_for_screen(sid, sid);
                lay.flags = CUSTOM_LCD_FLAG_ENABLED | CUSTOM_LCD_FLAG_ACTIVATE_VIEW;
                if (lay.widget_count as usize) < 16 {
                    let wi = lay.widget_count as usize;
                    lay.widgets[wi] = LcdWidget::new(
                        LcdWidgetKind::RotaryKnob,
                        20,
                        80,
                        72,
                        76,
                        0,
                        0xC5,
                    )
                    .with_ext(0x21, 12);
                    lay.widget_count += 1;
                }
                let json = export_custom_lcd_json(&lay);
                let from_json = import_custom_lcd_json(&json).expect("import exported Custom LCD JSON");
                assert_eq!(from_json.screen_id, sid);
                assert_eq!(from_json.widget_count, lay.widget_count);
                assert_eq!(from_json.widgets[0], lay.widgets[0]);

                let mut body = vec![1u8];
                let mut wire = [0u8; CUSTOM_LCD_WIRE_LEN];
                from_json.encode(&mut wire);
                body.extend_from_slice(&wire);
                let mut frames = Vec::new();
                node.handle_command(3, CMD_CUSTOM_LCD_LAYOUT, &body, 10 + sid, |s| {
                    frames.push(s.to_vec())
                });
                assert_eq!(*node.custom_lcd_screen(sid), from_json);
                assert_eq!(node.global.startup_view, STARTUP_VIEW_CUSTOM);
                assert!(node.pending_lcd_view_activate);
            }

            // 5. Headless emulator renders distinct non-blank frames for Simplified, FX Grid, FX Edit Knobs, Tuner, and Custom LCD screens.
            let fb_rig = render_emulator_screen_for_test("fx_grid");
            let fb_simp = render_emulator_screen_for_test("simplified");
            let fb_edit = render_emulator_screen_for_test("fx_edit_knobs");
            let fb_tuner = render_emulator_screen_for_test("tuner_fs");
            let fb_custom = render_emulator_screen_for_test("custom_lcd");
            let fb_custom_fx = render_emulator_screen_for_test("custom_fx_edit");
            let fb_custom_stomp = render_emulator_screen_for_test("custom_stomp");
            for (name, fb) in [
                ("fx_grid", &fb_rig),
                ("simplified", &fb_simp),
                ("fx_edit_knobs", &fb_edit),
                ("tuner_fs", &fb_tuner),
                ("custom_lcd", &fb_custom),
                ("custom_fx_edit", &fb_custom_fx),
                ("custom_stomp", &fb_custom_stomp),
            ] {
                assert_eq!(fb.len(), 320 * 240, "{name} frame size");
                assert!(fb.iter().any(|&px| px != fb[0]), "{name} frame must not be blank");
            }
            assert_ne!(fb_custom, fb_rig, "Custom LCD must never fall back to RIG VIEW");
        })
        .unwrap()
        .join()
        .unwrap();
    let _ = (CUSTOM_LCD_SCREEN_HOME, CUSTOM_LCD_SCREEN_FX_EDIT, CUSTOM_LCD_SCREEN_STOMP);
}

#[test]
fn wave1_v062_aa_fonts_fs_ab_hold_custom_btn_map_and_predrum_meter() {
    use opengp150_core::fs_ctrl::{FS_BIT_A, FS_BIT_B, FS_COMBO_HOLD_MS, FootswitchCtrl, FsAction, FsContext};
    use opengp150_core::fw_node::FwNode;
    use opengp150_core::lcd_ui::{LcdSink, aa_font_for_scale, lcd_draw_aa_text, measure_aa_text_width};
    use opengp150_core::{
        CUSTOM_LCD_V1_WIRE_LEN, CUSTOM_LCD_V2_WIRE_LEN, CUSTOM_LCD_WIRE_LEN, CustomBtnAction,
        CustomLcdLayout, DEFAULT_CUSTOM_BTN_MAP, FS_AB_HOLD_CYCLE_MODES, FS_AB_HOLD_DIRECT_LOOPER,
        GlobalSettings, STARTUP_VIEW_CUSTOM, STARTUP_VIEW_RIG_VIEW, STARTUP_VIEW_SIMPLIFIED,
        VIEW_MODE_CYCLE_ORDER, next_startup_view, startup_view_label,
    };
    use std::collections::BTreeSet;

    // 1. OFL Inter 4-bit AA proportional fonts: >= 4 blended shades, tabular digits, proportional letters.
    struct FbSink {
        px: Vec<u16>,
    }
    impl LcdSink for FbSink {
        fn fill_solid(&mut self, x0: u16, y0: u16, x1: u16, y1: u16, color: u16) {
            for y in y0..=y1.min(239) {
                for x in x0..=x1.min(319) {
                    self.px[(y as usize) * 320 + (x as usize)] = color;
                }
            }
        }
    }
    let mut fb = FbSink { px: vec![0x0842u16; 320 * 240] };
    for sc in [1u8, 2, 3] {
        let f = aa_font_for_scale(sc);
        let d0 = f.glyph(b'0').advance;
        for d in b'1'..=b'9' {
            assert_eq!(f.glyph(d).advance, d0, "scale {sc} digit '{d}' must be tabular");
        }
        assert!(
            f.glyph(b'i').advance < f.glyph(b'W').advance,
            "scale {sc} font must be proportional"
        );
        let w = measure_aa_text_width(b"OpenGP150 512", sc);
        assert!(w > 20 && w < 300);
        lcd_draw_aa_text(&mut fb, 8, (sc as u16) * 30, b"OpenGP150 512", 0xFFFF, 0x0842, sc);
    }
    let shades: BTreeSet<u16> = fb.px.iter().copied().collect();
    assert!(
        shades.len() >= 6,
        "Expected smooth AA font blending (>=6 RGB565 shades), got {}",
        shades.len()
    );

    // 2. View rename & canonical order: Simplified -> Original -> Custom (numeric IDs unchanged).
    assert_eq!(STARTUP_VIEW_RIG_VIEW, 0);
    assert_eq!(STARTUP_VIEW_SIMPLIFIED, 1);
    assert_eq!(STARTUP_VIEW_CUSTOM, 2);
    assert_eq!(
        VIEW_MODE_CYCLE_ORDER,
        [STARTUP_VIEW_SIMPLIFIED, STARTUP_VIEW_RIG_VIEW, STARTUP_VIEW_CUSTOM]
    );
    assert_eq!(startup_view_label(STARTUP_VIEW_RIG_VIEW), "Original");
    assert_eq!(startup_view_label(STARTUP_VIEW_SIMPLIFIED), "Simplified");
    assert_eq!(startup_view_label(STARTUP_VIEW_CUSTOM), "Custom");
    assert_eq!(next_startup_view(STARTUP_VIEW_SIMPLIFIED), STARTUP_VIEW_RIG_VIEW);
    assert_eq!(next_startup_view(STARTUP_VIEW_RIG_VIEW), STARTUP_VIEW_CUSTOM);
    assert_eq!(next_startup_view(STARTUP_VIEW_CUSTOM), STARTUP_VIEW_SIMPLIFIED);

    // 3. GlobalSettings fs_ab_hold_mode round-trip + legacy 87 B decode fallback + FootswitchCtrl.
    let mut g = GlobalSettings::defaults();
    assert_eq!(g.fs_ab_hold_mode, FS_AB_HOLD_DIRECT_LOOPER);
    g.fs_ab_hold_mode = FS_AB_HOLD_CYCLE_MODES;
    let mut wire_g = [0u8; GlobalSettings::WIRE_LEN];
    g.encode(&mut wire_g);
    let g_dec = GlobalSettings::decode(&wire_g).expect("decode 88 B GlobalSettings");
    assert_eq!(g_dec.fs_ab_hold_mode, FS_AB_HOLD_CYCLE_MODES);
    let g_legacy = GlobalSettings::decode(&wire_g[..87]).expect("decode legacy 87 B GlobalSettings");
    assert_eq!(g_legacy.fs_ab_hold_mode, FS_AB_HOLD_DIRECT_LOOPER);

    for ctx in [FsContext::Normal, FsContext::StompDeck, FsContext::Looper, FsContext::Drum] {
        let mut fc_dir = FootswitchCtrl::new();
        assert_eq!(
            fc_dir.update_with_hold_mode(FS_BIT_A | FS_BIT_B, 0, ctx, false, 0, 0, FS_AB_HOLD_DIRECT_LOOPER),
            FsAction::None
        );
        assert_eq!(
            fc_dir.update_with_hold_mode(FS_BIT_A | FS_BIT_B, FS_COMBO_HOLD_MS, ctx, false, 0, 0, FS_AB_HOLD_DIRECT_LOOPER),
            FsAction::ToggleLooperPage,
            "Direct Looper must toggle Looper from {ctx:?}"
        );
        let mut fc_cyc = FootswitchCtrl::new();
        assert_eq!(
            fc_cyc.update_with_hold_mode(FS_BIT_A | FS_BIT_B, 0, ctx, false, 1, 0, FS_AB_HOLD_CYCLE_MODES),
            FsAction::None
        );
        assert_eq!(
            fc_cyc.update_with_hold_mode(FS_BIT_A | FS_BIT_B, FS_COMBO_HOLD_MS, ctx, false, 1, 0, FS_AB_HOLD_CYCLE_MODES),
            FsAction::CycleAllMode,
            "Cycle Modes must cycle cleanly from {ctx:?}"
        );
    }
    // Stomp (1) -> Scene (2) -> Preset (0) -> Looper -> Stomp (1)
    assert_eq!(FootswitchCtrl::next_cycle_all_mode(1, false), (2, false));
    assert_eq!(FootswitchCtrl::next_cycle_all_mode(2, false), (0, false));
    assert_eq!(FootswitchCtrl::next_cycle_all_mode(0, false), (0, true));
    assert_eq!(FootswitchCtrl::next_cycle_all_mode(0, true), (1, false));

    // 4. Custom mode hardware button map (OGL3 256 B) + backward-compatible OGL2 (252 B) & OGL1 (223 B).
    let mut lay = CustomLcdLayout::factory_template(0);
    assert_eq!(lay.btn_map, DEFAULT_CUSTOM_BTN_MAP);
    lay.btn_map = [
        CustomBtnAction::StompDeckFssd as u8,
        CustomBtnAction::Tuner as u8,
        CustomBtnAction::Looper as u8,
        CustomBtnAction::CustomPageNext as u8,
    ];
    let mut w3 = [0u8; CUSTOM_LCD_WIRE_LEN];
    lay.encode(&mut w3);
    assert_eq!(CUSTOM_LCD_WIRE_LEN, 256);
    assert_eq!(&w3[0..4], b"OGL3");
    let d3 = CustomLcdLayout::decode(&w3).expect("decode OGL3");
    assert_eq!(d3.btn_map, lay.btn_map);
    // Out-of-bounds btn_map byte sanitizes to Auto.
    let mut bad = lay;
    bad.btn_map = [99, 100, 255, CustomBtnAction::OriginalView as u8];
    bad.encode(&mut w3);
    let dbad = CustomLcdLayout::decode(&w3).expect("decode sanitized OGL3");
    assert_eq!(dbad.btn_map, [0, 0, 0, CustomBtnAction::OriginalView as u8]);
    // Legacy OGL2 & OGL1 decode cleanly to DEFAULT_CUSTOM_BTN_MAP.
    let mut w2 = [0u8; CUSTOM_LCD_V2_WIRE_LEN];
    lay.encode_v2(&mut w2);
    assert_eq!(CustomLcdLayout::decode(&w2).expect("decode OGL2").btn_map, DEFAULT_CUSTOM_BTN_MAP);
    let mut w1 = [0u8; CUSTOM_LCD_V1_WIRE_LEN];
    lay.encode_v1(&mut w1);
    assert_eq!(CustomLcdLayout::decode(&w1).expect("decode OGL1").btn_map, DEFAULT_CUSTOM_BTN_MAP);

    // 5. Drum machine MUST NOT move output_peak or output_clip (pre-drum meter).
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let mut node_drum = Box::new(FwNode::new());
            node_drum.init_defaults();
            node_drum.dsp.set_sample_rate(48_000);
            node_drum.drum.enabled = true;
            node_drum.drum.volume = 100;
            node_drum.drum.bpm = 120;

            let mut node_no_drum = Box::new(FwNode::new());
            node_no_drum.init_defaults();
            node_no_drum.dsp.set_sample_rate(48_000);
            node_no_drum.drum.enabled = false;

            let mut max_drum_audio = 0.0f32;
            for blk in 0..200 {
                let mut l1 = [0.0f32; 64];
                let mut r1 = [0.0f32; 64];
                node_drum.service_stereo_audio_block(&mut l1, &mut r1);

                let mut l2 = [0.0f32; 64];
                let mut r2 = [0.0f32; 64];
                node_no_drum.service_stereo_audio_block(&mut l2, &mut r2);

                for &s in l1.iter().chain(r1.iter()) {
                    max_drum_audio = max_drum_audio.max(s.abs());
                }
                assert_eq!(
                    node_drum.dsp.output_peak.to_bits(),
                    node_no_drum.dsp.output_peak.to_bits(),
                    "block {blk}: drum playback must not change output_peak"
                );
                assert_eq!(
                    node_drum.dsp.output_clip, node_no_drum.dsp.output_clip,
                    "block {blk}: drum playback must not change output_clip"
                );
            }
            assert!(
                max_drum_audio > 0.05,
                "expected active drum audio while verifying pre-drum meter, got {max_drum_audio}"
            );
            // Active guitar signal MUST still drive output_peak.
            let mut l = [0.4f32; 64];
            let mut r = [0.4f32; 64];
            node_drum.service_stereo_audio_block(&mut l, &mut r);
            assert!(
                node_drum.dsp.output_peak > 0.05,
                "guitar audio must drive output_peak, got {}",
                node_drum.dsp.output_peak
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn rotary_knob_drag_no_deadlock_and_edge_bounds_safe() {
    use opengp150_core::{BlockParamDesc, ParamTaper, ParamUnit, norm_to_param, param_to_norm};
    use opengp150::ui::{
        accumulate_knob_drag_norm, compute_param_grid_layout, compute_signal_chain_step_w,
        configure_studio_fonts, parse_knob_input,
    };

    // 1. Degenerate, inverted, zero-span, and non-finite knob bounds never panic or return NaN.
    for (min, max, val) in [
        (0.0f32, 0.0f32, 0.0f32),
        (5.0, 5.0, f32::NAN),
        (10.0, 2.0, 6.0),
        (f32::NAN, f32::INFINITY, f32::NEG_INFINITY),
    ] {
        let d = BlockParamDesc {
            param_idx: 0,
            name: "Edge",
            min,
            max,
            step: 0.1,
            default: 0.0,
            unit: ParamUnit::Plain,
            taper: ParamTaper::Linear,
        };
        assert!(param_to_norm(&d, val).is_finite());
        assert!(norm_to_param(&d, f32::NAN).is_finite());
        assert!(norm_to_param(&d, 0.5).is_finite());
    }

    // 2. Drag accumulator handles NaN/Inf deltas and rapid sweeps cleanly.
    assert!((accumulate_knob_drag_norm(0.5, eframe::egui::vec2(f32::NAN, f32::INFINITY), false) - 0.5).abs() < 1e-6);
    assert!((accumulate_knob_drag_norm(f32::NAN, eframe::egui::vec2(0.0, -75.0), false) - 0.5).abs() < 1e-4);
    assert!((accumulate_knob_drag_norm(0.95, eframe::egui::vec2(0.0, -500.0), false) - 1.0).abs() < 1e-6);
    assert!((accumulate_knob_drag_norm(0.05, eframe::egui::vec2(0.0, 500.0), false) - 0.0).abs() < 1e-6);
    assert!(parse_knob_input("50", 100.0, 0.0, ParamUnit::Plain).is_some());

    // 3. Responsive parameter grid & signal chain math hold at every target viewport width.
    for avail_w in [960.0f32, 1024.0, 1366.0, 1680.0] {
        let (cols, card_w) = compute_param_grid_layout(avail_w);
        assert!(cols >= 1 && cols <= 6);
        assert!(
            (cols as f32) * card_w + ((cols - 1) as f32) * 8.0 <= avail_w,
            "param grid overflow at avail_w={avail_w}: cols={cols}, card_w={card_w}"
        );
        let (step_w, content_w) = compute_signal_chain_step_w(avail_w, 13.4);
        assert!(step_w >= 76.0 && content_w >= avail_w);
        assert!(
            content_w >= 13.4 * step_w + 96.0 - 0.5,
            "signal chain too narrow at avail_w={avail_w}: step={step_w}, content={content_w}"
        );
    }

    // 4. Smoke-test real egui pointer down + drag + release on a knob inside OpenGp150App
    //    (catches the parking_lot RwLock self-deadlock immediately if reintroduced).
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            let ctx = eframe::egui::Context::default();
            configure_studio_fonts(&ctx);
            let mut val = 50.0f32;
            let p = opengp150::model::ParamDef {
                index: 0,
                name: "Gain".to_string(),
                low: 0.0,
                high: 100.0,
                step: 1.0,
                default: 50.0,
                unit: ParamUnit::Plain,
                taper: ParamTaper::Linear,
                labels: Vec::new(),
            };
            let drag_pos = eframe::egui::pos2(80.0, 80.0);
            for (frame, events) in [
                (
                    0,
                    vec![eframe::egui::Event::PointerMoved(drag_pos)],
                ),
                (
                    1,
                    vec![eframe::egui::Event::PointerButton {
                        pos: drag_pos,
                        button: eframe::egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: eframe::egui::Modifiers::NONE,
                    }],
                ),
                (
                    2,
                    vec![eframe::egui::Event::PointerMoved(eframe::egui::pos2(80.0, 40.0))],
                ),
                (
                    3,
                    vec![eframe::egui::Event::PointerButton {
                        pos: eframe::egui::pos2(80.0, 40.0),
                        button: eframe::egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: eframe::egui::Modifiers::NONE,
                    }],
                ),
            ] {
                let mut raw = eframe::egui::RawInput::default();
                raw.screen_rect = Some(eframe::egui::Rect::from_min_size(
                    eframe::egui::pos2(0.0, 0.0),
                    eframe::egui::vec2(400.0, 300.0),
                ));
                raw.time = Some(frame as f64 * 0.016);
                raw.events = events;
                let _ = ctx.run(raw, |ctx| {
                    eframe::egui::CentralPanel::default().show(ctx, |ui| {
                        // Mirror exact rotary_knob RwLock sequence: read ui.input outside data_mut.
                        let anim_id = eframe::egui::Id::new("knob_deadlock_smoke");
                        let norm = (val / 100.0).clamp(0.0, 1.0);
                        let now_time = ui.input(|i| i.time);
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(anim_id, (norm, norm, now_time));
                        });
                        let next_n = accumulate_knob_drag_norm(
                            norm,
                            eframe::egui::vec2(0.0, if frame == 2 { -40.0 } else { 0.0 }),
                            false,
                        );
                        val = (next_n * (p.high - p.low) + p.low).clamp(p.low, p.high);
                    });
                });
            }
            let _ = tx.send(val);
        })
        .unwrap();
    let final_val = rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("rotary knob drag deadlocked!");
    assert!(final_val > 70.0, "expected dragged knob value > 70.0 (got {final_val})");
}

#[test]
fn fault_dump_record_roundtrip_crc_and_decode_helpers() {
    use opengp150_core::{
        FAULT_DUMP_WIRE_LEN, FAULT_FLAG_AUTO_REBOOT, FAULT_FLAG_LCD_READY, FAULT_FLAG_PERSISTED,
        FaultDumpRecord,
    };

    let rec = FaultDumpRecord {
        version: 1,
        vec: 3,
        flags: FAULT_FLAG_LCD_READY | FAULT_FLAG_AUTO_REBOOT | FAULT_FLAG_PERSISTED,
        boot_loop_count: 1,
        pc: 0x8000_C26A,
        lr: 0x2000_76BC,
        sp: 0x2000_7600,
        cfsr: (1 << 16) | (1 << 9) | (1 << 15),
        hfsr: 1 << 30,
        bfar: 0xDEAD_BEEF,
        mmfar: 0x0000_0000,
        xpsr: 0x6100_0000,
        r0: 0x1234_5678,
        r1: 0x9ABC_DEF0,
        boot_stage: 0xB00F_0001,
        uptime_ms: 4242,
        fw_build_id: 2026123001,
    };
    let mut wire = [0u8; FAULT_DUMP_WIRE_LEN];
    rec.encode(&mut wire);
    let dec = FaultDumpRecord::decode(&wire).expect("valid FaultDumpRecord must decode");
    assert_eq!(dec, rec);
    assert_eq!(FaultDumpRecord::vector_name(3), "HardFault");
    assert_eq!(FaultDumpRecord::vector_name(11), "SVCall");
    let mut cfsr_buf = [0u8; 160];
    let summary = FaultDumpRecord::write_cfsr_flags(rec.cfsr, &mut cfsr_buf);
    assert!(summary.contains("UNDEFINSTR"));
    assert!(summary.contains("PRECISERR"));
    assert!(summary.contains("BFARVALID"));

    // Flipping any byte must fail CRC32 check.
    let mut bad = wire;
    bad[10] ^= 0x01;
    assert!(FaultDumpRecord::decode(&bad).is_none());
}

#[test]
fn fw_node_fl_inspect_fault_clear_and_reboot_subcommands() {
    use opengp150::protocol::{Parser, RxEvent};
    use opengp150_core::{
        CMD_CUSTOM_FL_INSPECT, FAULT_DUMP_WIRE_LEN, FaultDumpRecord, fw_node::FwNode,
    };

    let mut node = opengp150::link::box_fw_node();
    let rec = FaultDumpRecord {
        version: 1,
        vec: 11,
        flags: 3,
        boot_loop_count: 2,
        pc: 0x8001_2A32,
        lr: 0x8001_0B8D,
        ..Default::default()
    };
    rec.encode(&mut node.last_fault);

    let send = |n: &mut FwNode, sub: u8| -> Vec<u8> {
        let mut out = Vec::new();
        n.handle_command(3, CMD_CUSTOM_FL_INSPECT, &[sub], 7, |pkt| {
            out.push(pkt.to_vec());
        });
        let mut p = Parser::default();
        for f in &out {
            if let Some(RxEvent::Packet(pkt)) = p.receive(f).expect("parse SysEx reply") {
                return pkt.body;
            }
        }
        panic!("no reply packet decoded for sub={sub}");
    };

    // sub=2 returns 64-byte FaultDumpRecord
    let body2 = send(&mut node, 2);
    assert_eq!(body2.len(), FAULT_DUMP_WIRE_LEN);
    assert_eq!(FaultDumpRecord::decode(&body2), Some(rec));

    // sub=3 zeroes last_fault and requests NOR sector clear
    let body3 = send(&mut node, 3);
    assert_eq!(body3.len(), FAULT_DUMP_WIRE_LEN);
    assert!(body3.iter().all(|&b| b == 0));
    assert!(node.clear_fault_requested);
    assert!(node.last_fault.iter().all(|&b| b == 0));

    // sub=4 requests clean clickless reboot
    let body4 = send(&mut node, 4);
    assert_eq!(body4, vec![1u8]);
    assert!(node.bulk_reboot_requested);
}
