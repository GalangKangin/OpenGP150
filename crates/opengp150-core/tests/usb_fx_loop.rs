// SPDX-License-Identifier: GPL-3.0-only

use opengp150_core::dsp::{DspEngine, UsbFxLoopBlock};
use opengp150_core::uac2::{unpack_uac2_out_frames, unpack_uac2_out_packet};
use opengp150_core::{GlobalSettings, default_effect_id_for_category, effect_category_from_id, effect_param_descs};

#[test]
fn usb_loop_mode_round_trips_without_changing_existing_modes() {
    let mut wire = [0; GlobalSettings::WIRE_LEN];
    for mode in 0..=3 {
        let settings = GlobalSettings {
            usb_mode: mode,
            ..GlobalSettings::defaults()
        };
        settings.encode(&mut wire);
        assert_eq!(wire[6], mode);
        assert_eq!(GlobalSettings::decode(&wire).unwrap().usb_mode, mode);
    }
}

#[test]
fn usb_loop_effect_is_distinct_from_legacy_slots_and_has_send_return_params() {
    let id = default_effect_id_for_category(13);
    assert_eq!(id, 0xE40D_0001);
    assert_eq!(effect_category_from_id(id, 4), 13);
    let descs = effect_param_descs(id, 4);
    assert_eq!(descs.len(), 2);
    assert_eq!(descs[0].min, -30.0);
    assert_eq!(descs[0].max, 12.0);
    assert_eq!(descs[0].default, 0.0);
    assert_eq!(descs[1].min, -30.0);
    assert_eq!(descs[1].max, 12.0);
    assert_eq!(descs[1].default, 0.0);
}

#[test]
fn insert_exchanges_stereo_once_and_respects_bypass() {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            let mut dsp = DspEngine::new();
            for slot in &mut dsp.slots {
                slot.enabled = false;
            }

            for index in [1, 2] {
                dsp.slots[index].enabled = true;
                dsp.slots[index].effect_id = 0xE40D_0001;
            }
            let mut send = [[0.0; 64]; 2];
            let returns = [[0.5; 64], [-0.25; 64]];
            let (mut left, mut right) = ([0.125; 64], [0.125; 64]);
            let mut insert = UsbFxLoopBlock::new(&mut send, Some(&returns));
            dsp.process_stereo_block_with_usb_loop(&mut left, &mut right, Some(&mut insert));
            assert!(insert.visited());
            assert_eq!(send, [[0.125; 64]; 2]);
            assert_eq!([left, right], returns);

            dsp.global_bypass = true;
            let mut insert = UsbFxLoopBlock::new(&mut send, None);
            dsp.process_stereo_block_with_usb_loop(&mut left, &mut right, Some(&mut insert));
            assert!(!insert.visited());
            assert_eq!([left, right], returns);
            assert_eq!(send, [[0.0; 64]; 2]);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn playback_keeps_independent_pairs_in_both_high_speed_formats() {
    let pcm16 = [0x00, 0x40, 0x00, 0xc0, 0x00, 0x20, 0x00, 0x60];
    let pcm24 = [0, 0, 0, 0x40, 0, 0, 0, 0xc0, 0, 0, 0, 0x20, 0, 0, 0, 0x60];
    for (packet, bits) in [(&pcm16[..], 16), (&pcm24[..], 24)] {
        let mut frames = [[0.0; 4]; 1];
        assert_eq!(unpack_uac2_out_frames(packet, 4, bits, &mut frames), 1);
        assert_eq!(frames[0], [0.5, -0.5, 0.25, 0.75]);
        let (mut left, mut right) = ([0.0], [0.0]);
        assert_eq!(unpack_uac2_out_packet(packet, 4, bits, &mut left, &mut right), 1);
        assert_eq!([left[0], right[0]], [0.75, 0.25]);
    }
}

#[test]
fn insert_moves_relative_to_local_fx_and_sends_even_without_a_return() {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            let mut dsp = DspEngine::new();
            for slot in &mut dsp.slots {
                slot.enabled = false;
            }
            dsp.slots[0].effect_id = 0xE40B_0000; // VOL set to zero.
            dsp.slots[0].params.fill(0.0);
            dsp.slots[0].enabled = true;
            dsp.slots[1].effect_id = 0xE40D_0001;
            dsp.slots[1].enabled = true;

            let mut send = [[0.0; 64]; 2];
            let returns = [[0.5; 64], [-0.25; 64]];
            for _ in 0..16 {
                dsp.process_stereo_block(&mut [0.125; 64], &mut [0.25; 64]);
            }
            dsp.order[0] = 0;
            dsp.order[1] = 1;
            let (mut left, mut right) = ([0.125; 64], [0.25; 64]);
            let mut insert = UsbFxLoopBlock::new(&mut send, Some(&returns));
            dsp.process_stereo_block_with_usb_loop(&mut left, &mut right, Some(&mut insert));
            assert!(send.iter().flatten().all(|sample| sample.abs() < 0.0001));
            assert_eq!([left, right], returns);

            // A mono pre-effect must mute both channels of the stereo send.
            let (mut left, mut right) = ([0.125; 64], [0.125; 64]);
            let mut insert = UsbFxLoopBlock::new(&mut send, Some(&returns));
            dsp.process_stereo_block_with_usb_loop(&mut left, &mut right, Some(&mut insert));
            assert!(send.iter().flatten().all(|sample| sample.abs() < 0.0001));
            assert_eq!([left, right], returns);

            dsp.order.swap(0, 1);
            let (mut left, mut right) = ([0.125; 64], [0.25; 64]);
            let mut insert = UsbFxLoopBlock::new(&mut send, Some(&returns));
            dsp.process_stereo_block_with_usb_loop(&mut left, &mut right, Some(&mut insert));
            assert_eq!(send, [[0.125; 64], [0.25; 64]]);
            assert!(left.iter().chain(&right).all(|sample| sample.abs() < 0.0001));

            dsp.slots[0].enabled = false;
            let (mut left, mut right) = ([0.125; 64], [0.25; 64]);
            let mut insert = UsbFxLoopBlock::new(&mut send, None);
            dsp.process_stereo_block_with_usb_loop(&mut left, &mut right, Some(&mut insert));
            assert_eq!(send, [[0.125; 64], [0.25; 64]]);
            assert_eq!([left, right], [[0.0; 64]; 2]);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn firmware_capabilities_are_backward_compatible() {
    use opengp150_core::CustomFwInfo;
    let mut info = CustomFwInfo::open_default();
    let mut wire = [0; CustomFwInfo::WIRE_LEN];
    info.capabilities |= CustomFwInfo::USB_FX_LOOP;
    info.encode(&mut wire);
    assert_eq!(wire[7], 3);
    assert_eq!(CustomFwInfo::decode(&wire).unwrap().capabilities, 3);

    wire[7] = 1; // An existing firmware's 44-byte info reply.
    let old = CustomFwInfo::decode(&wire[..CustomFwInfo::LEGACY_WIRE_LEN]).unwrap();
    assert_eq!(old.capabilities & CustomFwInfo::USB_FX_LOOP, 0);
}
