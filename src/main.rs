// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 — Open-source GP-150 USB/BLE-MIDI controller, librarian & HTFW inspector.

use std::path::PathBuf;
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use opengp150::ble::scan_ble_devices;
use opengp150::firmware::{
    FirmwarePackage, FirmwarePreflightReport, FlashSafetyVerdict, format_custom_fw_version,
    format_fw_display,
};
use opengp150::link::{Link, TargetLink, VirtualFirmware, discover_ports};

static CLI_USE_BLE: AtomicBool = AtomicBool::new(false);

fn cli_connect() -> Result<Link, String> {
    if CLI_USE_BLE.load(Ordering::Relaxed) || std::env::var_os("OPENGP150_BLE").is_some() {
        Link::connect_ble(None)
    } else {
        Link::connect(None)
    }
}
use opengp150::model::{
    CATEGORY_SHORT_NAMES, effects_db, inspect_builtin_whitebox, inspect_custom_whitebox,
    prepare_whitebox_effect,
};
use opengp150::protocol::{CustomExtDiag, CustomNamDiag, LibraryKind, WhiteboxSpec, normalize_preset_slot};
use opengp150::ui::launch_suite_gui;
use opengp150_core::whitebox::parse_builtin_amp_name;

fn print_help() {
    println!(
        "OpenGP150 v{} (GPL-3.0-only)\n\
         Open-source controller, preset/IR/NAM librarian, custom firmware builder & HTFW inspector for GP-150.\n\n\
         USAGE:\n  \
           opengp150                          Launch custom hardware UI\n  \
           opengp150 --ports                  List paired USB-MIDI ports\n  \
           opengp150 --scan-ble               Scan for Bluetooth LE MIDI devices (GP-150 BLE)\n  \
           opengp150 --ble <cmd>              Connect any hardware command wirelessly via BLE\n  \
           opengp150 --probe [1..99]          Read preset & IR/NAM slots from GP-150\n  \
           opengp150 --flash-diag             Read live SPI NOR JEDEC/SR1-3/FlexSPI1 diagnostics\n  \
           opengp150 --audio-diag             Read live SAI1/eDMA/codec + NAM + MIDI runtime telemetry\n  \
           opengp150 --fault-diag             Read persistent crash dump & decode PC/LR/CFSR symbols\n  \
           opengp150 --clear-fault            Clear persisted crash dump on GP-150\n  \
           opengp150 --reboot                 Cleanly restart GP-150 App Mode & wait for USB reconnect\n  \
           opengp150 --midi-diag              Read live USB/BLE/TRS MIDI & Stomp diagnostics\n  \
           opengp150 --send-midi <hex...>     Send raw USB-MIDI bytes (e.g. \"C0 01\" or \"B0 14 7F\")\n  \
           opengp150 --ext-jack <0|1|2>       Set EXP/FS jack mode (0=DualFS, 1=ExtEXP, 2=TRSMidi)\n  \
           opengp150 --switch-stress [N]      Run N rapid NAM <-> non-NAM switches & check rec==0\n  \
           opengp150 --bt <on|off>            Enable or disable Bluetooth (Classic A2DP + BLE)\n  \
           opengp150 --cpu-mode <0..5>        Set CPU mode (0=Auto, 1=Eco, 2=Stock, 3=Boost, 4=Turbo, 5=Extreme 864)\n  \
           opengp150 --scene <1..4>           Switch active preset scene (S1..S4)\n  \
           opengp150 --looper <op>            Looper status/rec/stop/undo/clear/pre/post\n  \
           opengp150 --inspect-whitebox <amp|file.amp>\n  \
                                              Inspect built-in schematic amp or .amp whitebox netlist\n  \
           opengp150 --inspect-fw <bin> [dir] Verify HTFW package CRC-16 & optionally unpack regions\n  \
           opengp150 --verify-fw <bin>        Run hardware preflight & partition checks (exit 0 if HW-safe)\n  \
           opengp150 --pack-fw <elf> <out>    Package compiled ARM ELF into HTFW .bin\n  \
           opengp150 --flash-fw <bin> [--virtual] Stream HTFW .bin via 5868USB SysEx update protocol\n  \
           opengp150 --recover-fcb [elf|bin]      Restore Sector 0 FCB via NXP ROM SDP (SE Blank RT Family)\n  \
           opengp150 --sdp-flash-inspect [elf|bin] Load RAM flash-loader via SDP and read JEDEC ID + SR1/SR2/SR3\n  \
           opengp150 --sdp-flash-unlock [--sr3 HEX] [--reboot-bl] [elf|bin]\n  \
                                                  Clear flash protection bits & test sector 0x38000 (after approval)\n  \
           opengp150 --emulator               Launch desktop GP-150 hardware emulator\n  \
           opengp150 --emulator --headless-screenshot <png>\n  \
                                              Render crisp Stomp Deck LCD frame headlessly to PNG\n  \
           opengp150 --emu-snapshot <screen> <png>\n  \
                                              Render LCD page (home|stomp|params|chain|global|setlist|rhythm|looper|tuner|autotrim)\n  \
           opengp150 --factory-reset <global|patches|all>\n  \
                                              Full factory reset on connected GP-150\n  \
           opengp150 --pack-fx <elf> <out.ogfx> --name <n> --category <cat> [--author <a>] [--state-bytes <N>] [--stereo] [--param Name:min:max:def ...]\n  \
                                              Pack ARM Thumb-2 PIC ELF into CRC-protected .ogfx plugin\n  \
           opengp150 --inspect-fx <file.ogfx> Inspect & validate an .ogfx plugin header, CRC & params\n  \
           opengp150 --upload-fx <file.ogfx> [--slot <0..7>] [--category <cat>] [--assign <1..12>] [--virtual]\n  \
                                              Upload custom C/C++ .ogfx plugin to GP-150\n  \
           opengp150 --list-fx [--virtual]    List all 8 Custom C/C++ FX slots & categories\n  \
           opengp150 --classify-fx <slot 0..7> <cat>\n  \
                                              Re-classify an installed FX (pre|wah|dst|amp|nr|cab|eq|mod|dly|rvb|vol|other)\n  \
           opengp150 --assign-fx <slot 0..7> <chain 1..12>\n  \
                                              Assign an installed Custom FX slot to a rig chain slot\n  \
           opengp150 --delete-fx <slot 0..7>  Delete a Custom C/C++ FX slot from GP-150\n  \
           opengp150 --help                   Show this help message",
        opengp150_core::FW_VERSION_STR
    );
}

fn cmd_ports() -> i32 {
    match discover_ports() {
        Ok(ports) => {
            if ports.is_empty() {
                println!("No paired MIDI ports found.");
            } else {
                for p in ports {
                    println!(
                        "{} [in={}, out={}] {}",
                        p.display_name,
                        p.in_index,
                        p.out_index,
                        if p.is_gp150 { "(GP-150 match)" } else { "" }
                    );
                }
            }
            0
        }
        Err(e) => {
            eprintln!("Error scanning MIDI ports: {e}");
            1
        }
    }
}

fn cmd_scan_ble() -> i32 {
    println!("Scanning for Bluetooth LE MIDI peripherals (2.5s)...");
    match scan_ble_devices(Duration::from_millis(2500)) {
        Ok(devs) => {
            if devs.is_empty() {
                println!("No BLE MIDI peripherals found (ensure Bluetooth is ON in GLOBAL SETUP).");
            } else {
                for d in devs {
                    println!(
                        "{} [{}]{}",
                        d.name,
                        d.id,
                        if d.is_gp150 { " (GP-150 match)" } else { "" }
                    );
                }
            }
            0
        }
        Err(e) => {
            eprintln!("Error scanning BLE devices: {e}");
            1
        }
    }
}

fn print_audio_hw_diag(d: &[u8; 32]) {
    let flags = d[0];
    let es7243e = (flags & 1) != 0;
    let es7243_alt = (flags & 2) != 0;
    let es8156 = (flags & 4) != 0;
    let sai_master = (flags & 8) != 0;
    let rmt_rx = (flags & 16) != 0;
    let bt_i2s = (flags & 32) != 0;
    let aux_i2s = (flags & 64) != 0;
    let bt_en = (flags & 128) != 0;
    let recoveries = d[1];
    let tcsr = u32::from_le_bytes(d[4..8].try_into().unwrap());
    let rcsr = u32::from_le_bytes(d[8..12].try_into().unwrap());
    let tfr0 = u32::from_le_bytes(d[12..16].try_into().unwrap());
    let rfr0 = u32::from_le_bytes(d[16..20].try_into().unwrap());
    let erq = u32::from_le_bytes(d[20..24].try_into().unwrap());
    let err = u32::from_le_bytes(d[24..28].try_into().unwrap());
    let rx_citer = u16::from_le_bytes(d[28..30].try_into().unwrap());
    let tx_citer = u16::from_le_bytes(d[30..32].try_into().unwrap());
    let hp_flags = d[2];
    let hp_plug = (hp_flags & 1) != 0;
    let hp_sw = (hp_flags & 2) != 0;
    let hp_trs = (hp_flags & 4) != 0;
    let bt_link = (hp_flags & 8) != 0;
    let bt_aud = (hp_flags & 16) != 0;
    let ble_con = (hp_flags & 32) != 0;
    let pmu_mode_ok = (hp_flags & 64) != 0;
    let bt_radio = (hp_flags & 128) != 0;
    let hp_mode = d[3] & 3;
    let uac_in_alt = (d[3] >> 2) & 3;
    let uac_out_alt = (d[3] >> 4) & 3;
    let pmu_ack = (d[3] & 0x40) != 0;
    let pmu_chg = (d[3] & 0x80) != 0;
    println!(
        "AudioHW: es7243e={es7243e} es7243_alt={es7243_alt} es8156={es8156} sai_master={sai_master} rec={recoveries} | \
         TCSR=0x{tcsr:08X} RCSR=0x{rcsr:08X} TFR0=0x{tfr0:08X} RFR0=0x{rfr0:08X} | \
         ERQ=0x{erq:08X} ERR=0x{err:08X} citer=(rx={rx_citer},tx={tx_citer}) | \
         hp=(plug={hp_plug},sw={hp_sw},trs={hp_trs},mode={hp_mode},aux_i2s={aux_i2s}) | \
         bt=(en={bt_en},link={bt_link},radio={bt_radio},aud={bt_aud},ble={ble_con},rmt_rx={rmt_rx},i2s={bt_i2s}) uac2=(in_alt={uac_in_alt},out_alt={uac_out_alt}) \
         pmu=(ack={pmu_ack},mode_ok={pmu_mode_ok},chg={pmu_chg})"
    );
}

fn print_bt_diag(d: &[u8; 32]) {
    let init_step = d[0];
    let aud_st = d[1];
    let ble_st = d[2];
    let ble_cli = d[3];
    let fl = d[4];
    let crc_err = d[5] & 0x0F;
    let timeouts = (d[5] >> 4) & 0x0F;
    let last_cmd = u16::from_le_bytes(d[6..8].try_into().unwrap());
    let ver = &d[8..12];
    let rx_acks = u16::from_le_bytes(d[12..14].try_into().unwrap());
    let rx_rmt = u16::from_le_bytes(d[14..16].try_into().unwrap());
    println!(
        "BtDiag: step={init_step} aud_st={aud_st} ble_st={ble_st} ble_cli={ble_cli} | \
         link={} en={} gpio1_10={} wait_ack={} rmt_q={} tx_pending={} | \
         crc_err={crc_err} spi_to={timeouts} last_cmd=0x{last_cmd:04X} fw_ver={:02X}.{:02X}.{:02X}.{:02X} | \
         rx_acks={rx_acks} rx_rmt={rx_rmt} | wire={:02X?} rmt={:02X?}",
        (fl & 1) != 0,
        (fl & 2) != 0,
        (fl & 4) != 0,
        (fl & 8) != 0,
        (fl & 16) != 0,
        (fl & 32) != 0,
        ver[0],
        ver[1],
        ver[2],
        ver[3],
        &d[16..24],
        &d[24..32]
    );
}

fn cmd_bt(enabled: bool) -> i32 {
    let mut link = match cli_connect() {
        Ok(l) => TargetLink::Hardware(l),
        Err(e) => {
            eprintln!("Connect failed: {e}");
            return 1;
        }
    };
    match link.set_bt_enabled(enabled) {
        Ok(d) => {
            println!("Bluetooth -> {}", if enabled { "ON" } else { "OFF" });
            print_bt_diag(&d);
            0
        }
        Err(e) => {
            eprintln!("Failed toggling Bluetooth: {e}");
            1
        }
    }
}

fn cmd_flash_diag() -> i32 {
    let mut link = match cli_connect() {
        Ok(l) => TargetLink::Hardware(l),
        Err(e) => {
            eprintln!("Connect failed: {e}");
            return 1;
        }
    };
    match link.flash_diag() {
        Ok(d) => {
            let mcr0 = u32::from_le_bytes(d[8..12].try_into().unwrap());
            let cscmr1 = u32::from_le_bytes(d[12..16].try_into().unwrap());
            println!(
                "FlashDiag: JEDEC={:02X} {:02X} {:02X} | SR1=0x{:02X} SR2=0x{:02X} SR3=0x{:02X} | wp={} qe={} | MCR0=0x{:08X} CSCMR1=0x{:08X}",
                d[0], d[1], d[2], d[3], d[4], d[5], d[6] != 0, d[7] != 0, mcr0, cscmr1
            );
            0
        }
        Err(e) => {
            eprintln!("Flash diag failed: {e}");
            1
        }
    }
}

fn print_nam_diag(n: &CustomNamDiag, rec: u8, cpu_pct: f32) {
    let route = match n.nam_route {
        1 => "L",
        2 => "R",
        _ => "L+R",
    };
    let fz = (n.flags & 1) != 0;
    let slot_en = (n.flags & 2) != 0;
    let cab_dedup = (n.flags & 4) != 0;
    let eff_mhz = if n.cpu_mhz > 0 { n.cpu_mhz as f32 } else { 600.0 };
    let budget = (eff_mhz * 1_000_000.0 * opengp150_core::AUDIO_BLOCK_SAMPLES as f32)
        / (opengp150_core::SAMPLE_RATE as f32);
    let nam_pct = (n.nam_cycles as f32) * (100.0 / budget);
    let cab_pct = (n.cab_cycles as f32) * (100.0 / budget);
    let isr_pct = (n.isr_cycles as f32) * (100.0 / budget);
    let peak_pct = (n.isr_peak_cycles as f32) * (100.0 / budget);
    println!(
        "NamDiag: loaded={} active={} slot={} (blk_en={slot_en}) shape={}chx{}L act={} route={route} | \
         frames={} pkL={:.4} pkR={:.4} dc={:.5} wt_crc=0x{:08X} | overrun_skips={} rec={rec} fpscr_fz={fz} | \
         nam_cyc={} ({nam_pct:.1}%) cab_cyc={} ({cab_pct:.1}% dedup={cab_dedup}) isr_cyc={}/{} ({isr_pct:.1}%) isr_peak={} ({peak_pct:.1}%) cpu={cpu_pct:.1}% clk={}MHz temp={}C | \
         sub_cyc: wb={} ir_b={} eq={} rvb={} dly={} mod={} other={} | bt_corr(m1,0,p1)=({},{},{}) valid={}",
        n.nam_loaded,
        n.nam_active,
        n.nam_slot,
        n.nam_channels,
        n.nam_layers,
        n.nam_activation,
        n.nam_frames,
        n.nam_peak_l,
        n.nam_peak_r,
        n.dc_offset,
        n.weight_crc32,
        n.overrun_skips,
        n.nam_cycles,
        n.cab_cycles,
        n.isr_cycles,
        budget as u32,
        n.isr_peak_cycles,
        n.cpu_mhz,
        n.die_temp_c,
        n.wb_cycles,
        n.ir_b_cycles,
        n.eq_cycles,
        n.reverb_cycles,
        n.delay_cycles,
        n.mod_cycles,
        n.other_fx_cycles,
        n.bt_corr[0],
        n.bt_corr[1],
        n.bt_corr[2],
        n.bt_corr_valid != 0,
    );
}

fn print_ext_diag(e: &CustomExtDiag) {
    let n = (e.pmu_raw_len as usize).clamp(4, 8);
    let mut hex_str = String::new();
    for i in 0..n {
        if i > 0 {
            hex_str.push(' ');
        }
        hex_str.push_str(&format!("{:02X}", e.pmu_raw[i]));
    }
    let vbus = (e.pmu_flags & 0x01) != 0;
    let usb_chg = (e.pmu_flags & 0x02) != 0;
    let rev = (e.pmu_flags & 0x04) != 0;
    let dc9v = (e.pmu_flags & 0x08) != 0;
    let chg = (e.pmu_flags & 0x10) != 0;
    let mode_ok = (e.pmu_flags & 0x20) != 0;
    let chg_pin = (e.pmu_flags & 0x40) != 0;
    let chg_state = opengp150_core::pmu::PmuChargeState::from_u8(e.pmu_chg_state);
    let chg_ma_str = if e.pmu_chg_ma == opengp150_core::pmu::CHG_MA_UNAVAILABLE {
        "N/A(PD-only)".to_string()
    } else {
        format!("{}mA", e.pmu_chg_ma)
    };
    let pct_str = if e.bat_pct <= 100 {
        format!("{}%", e.bat_pct)
    } else {
        "--%".to_string()
    };
    println!(
        "PmuDiag: raw=[{hex_str}] st=0x{:02X} aux=0x{:04X} tx={} ack={} | vbus={vbus} usb_chg={usb_chg} rev={rev} dc9v={dc9v} chg_path={chg} chg_pin={chg_pin} mode_ok={mode_ok} | power_state={} batt_mv={}mV ocv_mv={}mV filt_mv={}mV chg_ma={chg_ma_str} raw_soc={}% display_pct={pct_str} (adc={})",
        e.pmu_status,
        e.pmu_aux,
        e.pmu_tx,
        e.pmu_ack,
        chg_state.label(),
        e.bat_mv,
        e.pmu_ocv_mv,
        e.pmu_filt_mv,
        e.pmu_raw_soc,
        e.bat_adc_raw
    );
    println!(
        "StageDiag: gtr_in(pk={:.4},rms={:.4}) amp_in={:.4} stages=[{:.4}, {:.4}, {:.4}, {:.4}] amp_out={:.4}",
        e.guitar_in_peak,
        e.guitar_in_rms,
        e.amp_in_peak,
        e.amp_stage_peaks[0],
        e.amp_stage_peaks[1],
        e.amp_stage_peaks[2],
        e.amp_stage_peaks[3],
        e.amp_out_peak
    );
    let fmt_adc = |v: u16| -> String {
        if v <= 4095 { format!("{v}") } else { "N/A".to_string() }
    };
    let to_dbfs = |pk: f32| -> String {
        if pk.is_finite() && pk > 1e-6 {
            format!("{:.1} dBFS", 20.0 * pk.log10())
        } else {
            "-inf dBFS".to_string()
        }
    };
    println!(
        "HeadroomDiag: raw_adc_pk={:.5} ({}) post_dsp_pk={:.5} ({}) input_trim={}dB | codec_regs=[es8156_r12=0x{:02X}, es8156_r13=0x{:02X}, adc_pga=0x{:02X}, adc_ctl1=0x{:02X}]",
        e.raw_adc_peak,
        to_dbfs(e.raw_adc_peak),
        e.post_dsp_peak,
        to_dbfs(e.post_dsp_peak),
        e.input_trim_db,
        e.codec_regs[0],
        e.codec_regs[1],
        e.codec_regs[2],
        e.codec_regs[3],
    );
    let main_out_lbl = match e.main_out_mode {
        1 => "MonoSum",
        2 => "LeftOnly",
        _ => "Stereo",
    };
    if (e.mute_gpio_state & 0x80) != 0 {
        let g = e.mute_gpio_state;
        println!(
            "MainOutDiag: mode={} | g2_27(rev5v)={} g2_13={} g2_10={} g2_4={} hp_det(g1_22)={} hp_sw(g1_27)={} hp_trs(g2_5)={} | dac=[es8156_r12=0x{:02X}, es8156_r13=0x{:02X}]",
            main_out_lbl,
            g & 1,
            (g >> 1) & 1,
            (g >> 2) & 1,
            (g >> 3) & 1,
            (g >> 6) & 1,
            (g >> 4) & 1,
            (g >> 5) & 1,
            e.codec_regs[0],
            e.codec_regs[1],
        );
    } else {
        println!(
            "MainOutDiag: mode={} | gpio=N/A | dac=[es8156_r12=0x{:02X}, es8156_r13=0x{:02X}]",
            main_out_lbl,
            e.codec_regs[0],
            e.codec_regs[1],
        );
    }
    println!(
        "ExpDiag: exp1_raw={} exp2_raw={}",
        fmt_adc(e.exp1_raw),
        fmt_adc(e.exp2_raw)
    );
}

fn cmd_audio_diag() -> i32 {
    let mut link = match cli_connect() {
        Ok(l) => TargetLink::Hardware(l),
        Err(e) => {
            eprintln!("Connect failed: {e}");
            return 1;
        }
    };
    let mut rec = 0u8;
    if let Ok(d) = link.audio_hw_diag() {
        rec = d[1];
        print_audio_hw_diag(&d);
    }
    if let Ok(bt) = link.bt_diag() {
        print_bt_diag(&bt);
    }
    let mut last_cpu = 0.0f32;
    let mut poll_burst = |link: &mut TargetLink, label: &str| {
        let mut prev = None;
        for i in 0..6 {
            match link.custom_telemetry() {
                Ok(t) => {
                    let delta = prev.map(|p: u32| t.sai_blocks.wrapping_sub(p)).unwrap_or(0);
                    last_cpu = t.dsp_load_pct;
                    println!(
                        "[{label} #{i}] sai_blocks={} (+{delta}) in_pk={:.4} out_pk={:.4} nam={} cpu={:.1}%",
                        t.sai_blocks, t.input_peak, t.output_peak, t.nam_active, t.dsp_load_pct
                    );
                    prev = Some(t.sai_blocks);
                }
                Err(e) => println!("[{label} #{i}] err: {e}"),
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    };
    poll_burst(&mut link, "LIVE");
    if let Ok(d) = link.audio_hw_diag() {
        rec = d[1];
        print_audio_hw_diag(&d);
    }
    if let Ok(bt) = link.bt_diag() {
        print_bt_diag(&bt);
    }
    match link.read_nam_diag() {
        Ok(nd) => print_nam_diag(&nd, rec, last_cpu),
        Err(e) => println!("NamDiag: err={e}"),
    }
    match link.read_ext_diag() {
        Ok(ed) => print_ext_diag(&ed),
        Err(e) => println!("ExtDiag: err={e}"),
    }
    match link.get_midi_diag() {
        Ok(md) => print_midi_diag(&md),
        Err(e) => println!("MidiDiag: err={e}"),
    }
    match link.boot_diag() {
        Ok(bd) => {
            let prev = u32::from_le_bytes(bd[0..4].try_into().unwrap());
            let cur = u32::from_le_bytes(bd[4..8].try_into().unwrap());
            let srsr = u32::from_le_bytes(bd[8..12].try_into().unwrap());
            let ent = u32::from_le_bytes(bd[12..16].try_into().unwrap());
            println!(
                "BootDiag: prev=0x{prev:08X} cur=0x{cur:08X} srsr=0x{srsr:08X} entry=0x{ent:08X} \
                 (usb_clk={} rs={} addr={} dc={} ic={} mpu={} gpr0=0x{:04X})",
                (ent & 1) != 0,
                (ent & 2) != 0,
                (ent & 4) != 0,
                (ent & 8) != 0,
                (ent & 16) != 0,
                (ent & 32) != 0,
                ent >> 16
            );
        }
        Err(e) => println!("BootDiag: err={e}"),
    }
    match link.fault_diag() {
        Ok(Some(f)) => print_fault_dump(&f),
        Ok(None) => println!("LastFault: none"),
        Err(e) => println!("LastFault: err={e}"),
    }
    0
}

fn lookup_elf_symbol(addr: u32) -> Option<String> {
    if addr == 0 {
        return None;
    }
    let data = std::fs::read("target/thumbv7em-none-eabihf/release/opengp150-fw").ok()?;
    if data.len() < 52 || &data[0..4] != b"\x7fELF" || data[4] != 1 || data[5] != 1 {
        return None;
    }
    let u16_le = |off: usize| -> Option<u16> {
        let s = data.get(off..off + 2)?;
        Some(u16::from_le_bytes([s[0], s[1]]))
    };
    let u32_le = |off: usize| -> Option<u32> {
        let s = data.get(off..off + 4)?;
        Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    };
    let e_shoff = u32_le(32)? as usize;
    let e_shentsize = u16_le(46)? as usize;
    let e_shnum = u16_le(48)? as usize;
    let e_shstrndx = u16_le(50)? as usize;
    if e_shentsize < 40 || e_shstrndx >= e_shnum {
        return None;
    }
    let shstr_off = u32_le(e_shoff + e_shstrndx * e_shentsize + 16)? as usize;
    let cstr = |off: usize| -> Option<&str> {
        let rest = data.get(off..)?;
        let nul = rest.iter().position(|&b| b == 0)?;
        std::str::from_utf8(&rest[..nul]).ok()
    };
    let mut symtab = None;
    let mut strtab_off = None;
    for i in 0..e_shnum {
        let base = e_shoff + i * e_shentsize;
        let name_off = u32_le(base)? as usize;
        let sh_type = u32_le(base + 4)?;
        let sh_offset = u32_le(base + 16)? as usize;
        let sh_size = u32_le(base + 20)? as usize;
        let sh_entsize = u32_le(base + 36)? as usize;
        if sh_type == 2 && sh_entsize >= 16 {
            symtab = Some((sh_offset, sh_size, sh_entsize));
        } else if cstr(shstr_off + name_off) == Some(".strtab") {
            strtab_off = Some(sh_offset);
        }
    }
    let (sym_off, sym_sz, ent_sz) = symtab?;
    let str_off = strtab_off?;
    let needle = addr & !1;
    let mut best: Option<(u32, String)> = None;
    let n = sym_sz / ent_sz;
    for i in 0..n {
        let base = sym_off + i * ent_sz;
        let st_name = u32_le(base)? as usize;
        let st_value = u32_le(base + 4)? & !1;
        let st_size = u32_le(base + 8)?;
        if st_value == 0 || needle < st_value {
            continue;
        }
        if st_size > 0 && needle >= st_value.saturating_add(st_size) {
            continue;
        }
        if let Some(nm) = cstr(str_off + st_name)
            && !nm.is_empty()
            && !nm.starts_with('$')
            && best.as_ref().is_none_or(|(bv, _)| st_value >= *bv)
        {
            best = Some((st_value, nm.to_string()));
        }
    }
    best.map(|(bv, nm)| format!("{nm}+0x{:X}", needle - bv))
}

fn print_fault_dump(f: &opengp150_core::FaultDumpRecord) {
    let pc_sym = lookup_elf_symbol(f.pc).map(|s| format!(" ({s})")).unwrap_or_default();
    let lr_sym = lookup_elf_symbol(f.lr).map(|s| format!(" ({s})")).unwrap_or_default();
    let mut cfsr_buf = [0u8; 160];
    let cfsr_desc = opengp150_core::FaultDumpRecord::write_cfsr_flags(f.cfsr, &mut cfsr_buf);
    let hfsr_desc = match (f.hfsr & (1 << 30) != 0, f.hfsr & (1 << 1) != 0) {
        (true, true) => "FORCED|VECTTBL",
        (true, false) => "FORCED",
        (false, true) => "VECTTBL",
        _ => "none",
    };
    println!(
        "LastFault: VEC={} ({}) | loop={} flags=0x{:02X} persisted={} uptime={}ms build=#{} stage=0x{:08X}",
        f.vec,
        opengp150_core::FaultDumpRecord::vector_name(f.vec),
        f.boot_loop_count,
        f.flags,
        (f.flags & opengp150_core::FAULT_FLAG_PERSISTED) != 0,
        f.uptime_ms,
        f.fw_build_id,
        f.boot_stage
    );
    println!("  PC=0x{:08X}{pc_sym}", f.pc);
    println!("  LR=0x{:08X}{lr_sym}", f.lr);
    println!(
        "  SP=0x{:08X} xPSR=0x{:08X} R0=0x{:08X} R1=0x{:08X}",
        f.sp, f.xpsr, f.r0, f.r1
    );
    println!(
        "  CFSR=0x{:08X} ({cfsr_desc}) | HFSR=0x{:08X} ({hfsr_desc}) | BFAR=0x{:08X} MMFAR=0x{:08X}",
        f.cfsr, f.hfsr, f.bfar, f.mmfar
    );
}

fn cmd_fault_diag() -> i32 {
    let mut link = match cli_connect() {
        Ok(l) => TargetLink::Hardware(l),
        Err(e) => {
            eprintln!("Connect failed: {e}");
            return 1;
        }
    };
    match link.fault_diag() {
        Ok(Some(f)) => {
            print_fault_dump(&f);
            0
        }
        Ok(None) => {
            println!("LastFault: none");
            0
        }
        Err(e) => {
            eprintln!("FaultDiag error: {e}");
            1
        }
    }
}

fn cmd_clear_fault() -> i32 {
    let mut link = match cli_connect() {
        Ok(l) => TargetLink::Hardware(l),
        Err(e) => {
            eprintln!("Connect failed: {e}");
            return 1;
        }
    };
    match link.clear_fault_diag() {
        Ok(()) => {
            println!("Cleared persisted crash dump.");
            0
        }
        Err(e) => {
            eprintln!("ClearFault error: {e}");
            1
        }
    }
}

fn cmd_reboot() -> i32 {
    let mut link = match cli_connect() {
        Ok(l) => TargetLink::Hardware(l),
        Err(e) => {
            eprintln!("Connect failed: {e}");
            return 1;
        }
    };
    if let Err(e) = link.reboot_app() {
        eprintln!("Reboot request failed: {e}");
        return 1;
    }
    drop(link);
    println!("Reboot command sent; waiting for GP-150 USB reconnect...");
    std::thread::sleep(std::time::Duration::from_millis(4000));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    loop {
        if let Ok(hw) = cli_connect() {
            let mut l = TargetLink::Hardware(hw);
            println!("Rebooted & reconnected cleanly!");
            if let Ok(bd) = l.boot_diag() {
                let prev = u32::from_le_bytes(bd[0..4].try_into().unwrap());
                let cur = u32::from_le_bytes(bd[4..8].try_into().unwrap());
                let srsr = u32::from_le_bytes(bd[8..12].try_into().unwrap());
                let ent = u32::from_le_bytes(bd[12..16].try_into().unwrap());
                println!(
                    "BootDiag: prev=0x{prev:08X} cur=0x{cur:08X} srsr=0x{srsr:08X} entry=0x{ent:08X}"
                );
            }
            if let Ok(Some(f)) = l.fault_diag() {
                print_fault_dump(&f);
            } else {
                println!("LastFault: none");
            }
            return 0;
        }
        if std::time::Instant::now() >= deadline {
            eprintln!("Timed out waiting for GP-150 to reconnect after reboot.");
            return 1;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

fn print_midi_diag(md: &opengp150::protocol::MidiDiagSnapshot) {
    let src_name = match md.midi_in_source {
        0 => "TRS",
        1 => "USB",
        2 => "BLE",
        _ => "All",
    };
    let jack_name = match md.jack_mode {
        0 => "DualFS",
        1 => "ExtEXP",
        _ => "TRSMidi",
    };
    let tr_name = if md.last_status == 0 {
        "-"
    } else {
        match md.last_transport {
            0 => "USB",
            1 => "BLE",
            2 => "TRS",
            _ => "-",
        }
    };
    let learn = opengp150::protocol::MidiLearnState::decode(&md.learn_wire)
        .unwrap_or(opengp150::protocol::MidiLearnState::Idle);
    println!(
        "MidiDiag: usb_rx={} ble_rx={} trs_rx={} tx={} | last=({} {:02X} {:02X} {:02X}) | ch={} src={} jack={} fs_mode={} stomp_mask=0x{:03X} clk_bpm={}({}) learn={learn:?}",
        md.usb_midi_rx,
        md.ble_midi_rx,
        md.trs_midi_rx,
        md.usb_midi_tx,
        tr_name,
        md.last_status,
        md.last_d1,
        md.last_d2,
        md.midi_ch,
        src_name,
        jack_name,
        match md.footswitch_mode {
            0 => "Patch",
            1 => "Stomp",
            2 => "Scenes",
            _ => "Hybrid",
        },
        md.stomp_active_mask,
        md.clock_bpm,
        if md.clock_locked { "lock" } else { "idle" },
    );
}

fn cmd_midi_diag() -> i32 {
    let mut link = match cli_connect() {
        Ok(l) => TargetLink::Hardware(l),
        Err(e) => {
            eprintln!("Connect failed: {e}");
            return 1;
        }
    };
    match link.get_midi_diag() {
        Ok(md) => {
            print_midi_diag(&md);
            0
        }
        Err(e) => {
            eprintln!("MidiDiag failed: {e}");
            1
        }
    }
}

fn cmd_send_midi(hex_args: &[String]) -> i32 {
    let mut bytes = Vec::new();
    for part in hex_args {
        for tok in part.split(|c: char| c.is_whitespace() || c == ',') {
            let t = tok.trim().trim_start_matches("0x").trim_start_matches("0X");
            if t.is_empty() {
                continue;
            }
            match u8::from_str_radix(t, 16) {
                Ok(b) => bytes.push(b),
                Err(e) => {
                    eprintln!("Invalid hex byte '{t}': {e}");
                    return 2;
                }
            }
        }
    }
    if bytes.is_empty() {
        eprintln!("--send-midi requires at least 1 hex byte (e.g. \"C0 01\" or \"B0 14 7F\")");
        return 2;
    }
    let mut link = match cli_connect() {
        Ok(l) => TargetLink::Hardware(l),
        Err(e) => {
            eprintln!("Connect failed: {e}");
            return 1;
        }
    };
    if let Err(e) = link.send_raw_midi(&bytes) {
        eprintln!("send_raw_midi failed: {e}");
        return 1;
    }
    std::thread::sleep(std::time::Duration::from_millis(50));
    match link.get_midi_diag() {
        Ok(md) => {
            print_midi_diag(&md);
            0
        }
        Err(e) => {
            eprintln!("MidiDiag after send failed: {e}");
            1
        }
    }
}

fn cmd_ext_jack(mode: u8) -> i32 {
    let mut link = match cli_connect() {
        Ok(l) => TargetLink::Hardware(l),
        Err(e) => {
            eprintln!("Connect failed: {e}");
            return 1;
        }
    };
    let mut g = match link.get_global() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("get_global failed: {e}");
            return 1;
        }
    };
    g.ext_jack_mode = mode.min(2);
    if g.ext_jack_mode != 1 {
        g.exp_source = 0;
    } else if g.exp_source == 0 {
        // Selecting Ext EXP enables EXP2 immediately alongside built-in EXP1.
        g.exp_source = 2;
    }
    match link.set_global(&g) {
        Ok(rb) => {
            println!(
                "ext_jack_mode={} exp_source={} midi_in_source={} footswitch_mode={}",
                rb.ext_jack_mode, rb.exp_source, rb.midi_in_source, rb.footswitch_mode
            );
            0
        }
        Err(e) => {
            eprintln!("set_global failed: {e}");
            1
        }
    }
}

fn cmd_probe(slot: Option<u16>) -> i32 {
    let mut link = match cli_connect() {
        Ok(l) => TargetLink::Hardware(l),
        Err(e) => {
            eprintln!("Connect failed: {e}");
            return 1;
        }
    };
    println!("Connected: {}", link.label());
    match link.custom_info() {
        Ok(info) => {
            let banner = String::from_utf8_lossy(&info.banner)
                .trim_end_matches('\0')
                .to_string();
            let arch = String::from_utf8_lossy(&info.arch)
                .trim_end_matches('\0')
                .to_string();
            let build_meta = if info.build_id > 0 {
                format!(
                    " | Build #{} ({})",
                    info.build_id,
                    info.git_hash_opt().unwrap_or("unknown")
                )
            } else {
                String::new()
            };
            println!(
                "Firmware: {banner} v{}{build_meta} ({arch}, {} Hz / {} samples)",
                format_custom_fw_version(&info),
                info.sample_rate,
                info.block_samples
            );
            if let Ok(t1) = link.custom_telemetry() {
                std::thread::sleep(std::time::Duration::from_millis(200));
                let t2 = link.custom_telemetry().unwrap_or(t1);
                let bat_str = if t2.battery_pct <= 100 {
                    format!("{}%", t2.battery_pct)
                } else {
                    "--%".to_string()
                };
                println!(
                    "Telemetry: sai_blocks={} (+{} in 200ms) | spi_tx={} spi_rx={} | in_pk={:.4} out_pk={:.4} | cpu={:.1}% | bypass={} | scene={} (valid={}) mask=0x{:03x} | bat={bat_str} chg={}",
                    t2.sai_blocks,
                    t2.sai_blocks.wrapping_sub(t1.sai_blocks),
                    t2.spi_tx_frames,
                    t2.spi_rx_frames,
                    t2.input_peak,
                    t2.output_peak,
                    t2.dsp_load_pct,
                    t2.global_bypass,
                    t2.active_scene + 1,
                    t2.scene_valid,
                    t2.active_blocks_mask & 0x0FFF,
                    t2.battery_charging
                );
            }
            if let Ok(g) = link.get_global() {
                println!(
                    "Global: output_vol={} input_db={} hp_mode={} main_out={} no_cab=({},{}) eq_en={} eq_post={} | bt_vol={} usb_audio_vol={} usb_rec_vol={} usb_mode={} usb_charge={} lcd_brt={}% exp_src={} ext_jack={} midi_ch={} midi_src={} fs_mode={} midi_tx_fb={} midi_clk={}",
                    g.output_vol,
                    g.input_level_db,
                    g.hp_mode,
                    g.main_out_mode,
                    g.no_cab_left,
                    g.no_cab_right,
                    g.eq_enabled,
                    g.eq_post,
                    g.bt_vol,
                    g.usb_audio_vol,
                    g.usb_rec_vol,
                    g.usb_mode,
                    g.usb_charge,
                    g.lcd_brightness,
                    g.exp_source,
                    g.ext_jack_mode,
                    g.midi_channel,
                    g.midi_in_source,
                    g.footswitch_mode,
                    g.midi_tx_feedback,
                    g.midi_clock_sync,
                );
            }
            match link.fault_diag() {
                Ok(Some(f)) => print_fault_dump(&f),
                Ok(None) => println!("LastFault: none"),
                Err(_) => {}
            }
        }
        Err(_) => println!("Firmware: Stock GP-150 (Factory HT-MIDI Mode 2)"),
    }

    let slot = slot.map(|s| {
        let norm = normalize_preset_slot(s);
        if norm != s {
            eprintln!("Note: preset P{s:03} does not exist (presets are P001..=P099); probing P{norm:03}.");
        }
        norm
    });
    match link.read_preset(slot) {
        Ok(preset) => {
            let db = effects_db();
            println!(
                "Device: {} | P{:03} | Name: '{}'",
                preset.device_name, preset.slot, preset.name
            );
            for (pos, &slot_idx) in preset.order.iter().enumerate() {
                let s = (slot_idx as usize).min(11);
                let m = &preset.modules[s];
                let is_empty = opengp150_core::is_effect_empty(m.effect_id);
                let cat = opengp150_core::effect_category_from_id(m.effect_id, s);
                let fx_name = if is_empty {
                    "Empty"
                } else {
                    db.locate(Some(cat), m.effect_id)
                        .map(|(_, fx)| fx.name.as_str())
                        .unwrap_or("Unknown")
                };
                let route_tag = match preset.routes[s] {
                    1 => " [L ONLY]",
                    2 => " [R ONLY]",
                    _ => "",
                };
                println!(
                    "  {:2}. {} [{}] -> {} (0x{:08x}){route_tag}",
                    pos + 1,
                    if is_empty { "---" } else { CATEGORY_SHORT_NAMES.get(cat).copied().unwrap_or("BLK") },
                    if is_empty {
                        "EMPTY"
                    } else if m.enabled {
                        "ON "
                    } else {
                        "OFF"
                    },
                    fx_name,
                    m.effect_id
                );
                if !is_empty && cat == 3 {
                    println!(
                        "       NAM params: Gain={:.1} Out={:.1}dB B={:.1} M={:.1} T={:.1} EQ={:.0} Slot={:.0} InCal={:.1}dBu Pwr={:.0} Pres={:.1} Res={:.1}",
                        m.params[opengp150_core::NAM_GAIN_PARAM_IDX],
                        m.params[1],
                        m.params[2],
                        m.params[3],
                        m.params[4],
                        m.params[5],
                        m.params[opengp150_core::NAM_SLOT_PARAM_IDX],
                        m.params[opengp150_core::NAM_IN_CAL_PARAM_IDX],
                        m.params[opengp150_core::NAM_PWR_AMP_PARAM_IDX],
                        m.params[opengp150_core::NAM_PRES_PARAM_IDX],
                        m.params[opengp150_core::NAM_RES_PARAM_IDX],
                    );
                } else if !is_empty && cat == 9 {
                    println!(
                        "       DLY params: Mix={:.1}% FB={:.1}% Time/L={:.1}ms Sync={:.0} LoCut/R={:.1} HiCut={:.0}Hz",
                        m.params[0], m.params[1], m.params[2], m.params[3], m.params[4], m.params[5],
                    );
                } else if !is_empty && cat == 10 {
                    println!(
                        "       RVB params: Mix={:.1}% Decay={:.0}ms PreDly={:.1}ms OutMode={:.0}",
                        m.params[0],
                        m.params[1],
                        m.params[2],
                        m.params[opengp150_core::RVB_STEREO_PARAM_IDX],
                    );
                }
            }
            if let Ok(d) = link.get_drum() {
                let div_lbl = opengp150_core::drums::DRUM_SUBDIV_NAMES
                    .get(d.subdivision as usize)
                    .copied()
                    .unwrap_or("1/4");
                println!(
                    "DrumState: en={} bpm={} style={} div={} vol={}% sync={}",
                    d.enabled, d.bpm, d.style, div_lbl, d.volume, d.sync
                );
            }
        }
        Err(e) => {
            eprintln!("Failed reading preset: {e}");
            return 1;
        }
    }

    for kind in [LibraryKind::CabIr, LibraryKind::Nam] {
        match link.read_library_slots(kind) {
            Ok(slots) => {
                let used = slots.iter().filter(|s| s.occupied).count();
                println!("{} slots: {used}/{} occupied", kind.label(), slots.len());
            }
            Err(e) => eprintln!("{} slot read error: {e}", kind.label()),
        }
    }
    0
}

fn print_preflight_summary(report: &FirmwarePreflightReport) {
    let verdict_str = match report.verdict {
        FlashSafetyVerdict::SafeForStockHardware => "SAFE FOR PHYSICAL GP-150 HARDWARE",
        FlashSafetyVerdict::BlockedInvalidIntegrity => "BLOCKED (CRC / INTEGRITY FAILURE)",
        FlashSafetyVerdict::BlockedExperimentalFirmware => {
            "BLOCKED ON PHYSICAL HARDWARE (EXPERIMENTAL / INCOMPLETE DRIVERS)"
        }
    };
    println!(
        "Preflight verdict: {verdict_str} | virtual_ok={} | hw_ok={} | wire_frames={} (19B chunks)",
        report.virtual_flash_allowed, report.hardware_flash_allowed, report.total_wire_frames
    );
    if let Some(app) = &report.app_header {
        println!(
            "  App 0x62 header: prefix={} tag='{}' ITCM=0x{:08x}+{} -> 0x{:08x}, SDRAM=0x{:08x}+{} -> 0x{:08x} | SP={:?} Reset={:?} IRQs={}",
            if app.is_stock_ff_prefix {
                "0xFF*8"
            } else if app.is_custom_ogpf {
                "OGPF"
            } else {
                "other"
            },
            app.tag_ascii,
            app.s1_off,
            app.s1_len,
            app.s1_dst,
            app.s2_off,
            app.s2_len,
            app.s2_dst,
            app.initial_sp.map(|v| format!("0x{v:08x}")),
            app.reset_vector.map(|v| format!("0x{v:08x}")),
            app.active_irq_handlers,
        );
    }
    for d in &report.region_diagnostics {
        println!(
            "  Diag #{}: kind=0x{:02x} role='{}' wire={} B ({} chunks) -> {}",
            d.index, d.kind, d.expected_partition, d.stream_wire_len, d.nibble_chunks, d.note
        );
    }
    for r in &report.blocking_reasons {
        println!("  [BLOCK] {r}");
    }
    for w in &report.warnings {
        println!("  [WARN]  {w}");
    }
}

fn cmd_inspect_fw(path: PathBuf, unpack_dir: Option<PathBuf>) -> i32 {
    let pkg = match FirmwarePackage::load_file(&path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Firmware inspect failed: {e}");
            return 1;
        }
    };
    println!(
        "{} {} | format v{} | file={} bytes (declared {}) | decompressed={} bytes",
        pkg.device_name,
        pkg.version,
        pkg.format_version,
        pkg.actual_file_size,
        pkg.declared_file_size,
        pkg.decompressed_size
    );
    println!(
        "Header CRC-16/MODBUS: expected 0x{:04x}, actual 0x{:04x} [{}]",
        pkg.header_crc_expected,
        pkg.header_crc_actual,
        if pkg.header_crc_ok { "OK" } else { "MISMATCH" }
    );
    for r in &pkg.regions {
        println!(
            "  Region {}: kind=0x{:02x} load=0x{:08x} off=0x{:06x} len={} crc=0x{:04x} [{}]",
            r.index,
            r.kind,
            r.load_addr,
            r.stream_off,
            r.payload_len,
            r.crc16_expected,
            if r.crc_ok { "OK" } else { "MISMATCH" }
        );
    }
    let report = pkg.preflight();
    print_preflight_summary(&report);
    if let Some(dir) = unpack_dir {
        match pkg.unpack_regions(&dir) {
            Ok(n) => println!("Unpacked {n} regions to {}", dir.display()),
            Err(e) => {
                eprintln!("Unpack failed: {e}");
                return 1;
            }
        }
    }
    0
}

fn cmd_verify_fw(path: PathBuf) -> i32 {
    let pkg = match FirmwarePackage::load_file(&path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Firmware verify failed: {e}");
            return 1;
        }
    };
    println!("{} {} ({} regions)", pkg.device_name, pkg.version, pkg.regions.len());
    if let Some(id) = &pkg.build_identity {
        println!(
            "  Build Identity: v{} · Build #{} · commit {}",
            id.version_str_opt().unwrap_or(&pkg.version),
            id.build_id,
            id.git_hash_opt().unwrap_or("unknown"),
        );
    }
    let report = pkg.preflight();
    print_preflight_summary(&report);
    if report.hardware_flash_allowed { 0 } else { 1 }
}

fn cmd_pack_fw(elf_path: PathBuf, out_path: PathBuf) -> i32 {
    let elf_bytes = match std::fs::read(&elf_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Failed reading ELF {}: {e}", elf_path.display());
            return 1;
        }
    };
    let ver = opengp150_core::FW_VERSION;
    let pkg_bytes = match FirmwarePackage::build_from_arm_elf(&elf_bytes, "GP-150", ver) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("HTFW pack failed: {e}");
            return 1;
        }
    };
    if let Err(e) = std::fs::write(&out_path, &pkg_bytes) {
        eprintln!("Failed writing {}: {e}", out_path.display());
        return 1;
    }
    println!(
        "Packaged GP-150 (OpenGP150-FW v{}) -> {} ({} bytes)",
        format_fw_display(ver),
        out_path.display(),
        pkg_bytes.len()
    );
    0
}

fn cmd_flash_fw(bin_path: PathBuf, use_virtual: bool) -> i32 {
    let bytes = match std::fs::read(&bin_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Failed reading {}: {e}", bin_path.display());
            return 1;
        }
    };
    let mut target = if use_virtual {
        TargetLink::Virtual(VirtualFirmware::default())
    } else {
        match Link::connect(None) {
            Ok(l) => TargetLink::Hardware(l),
            Err(e) => {
                eprintln!("Connect failed: {e}");
                return 1;
            }
        }
    };
    println!("Flashing {} -> {}", bin_path.display(), target.label());
    match target.flash_firmware_htfw(&bytes, |pct, msg| {
        if pct == 0.0 || pct >= 1.0 {
            println!("  [{:3}%] {msg}", (pct * 100.0) as u32);
        }
    }) {
        Ok(st) => {
            println!(
                "Done: state={} regions={} rx={}/{} B crc16=0x{:04X} ok={}",
                st.state, st.regions_done, st.received_len, st.expected_len, st.crc16, st.ok
            );
            if st.ok { 0 } else { 1 }
        }
        Err(e) => {
            eprintln!("Flash failed: {e}");
            1
        }
    }
}

fn cmd_pack_fx(args: &[String]) -> i32 {
    if args.len() < 2 {
        eprintln!(
            "Usage: opengp150 --pack-fx <in.elf> <out.ogfx> --name <name> --category <cat> [--author <a>] [--state-bytes <N>] [--stereo] [--param Name:min:max:def ...]"
        );
        return 2;
    }
    let in_elf = PathBuf::from(&args[0]);
    let out_ogfx = PathBuf::from(&args[1]);
    let mut name = String::from("Custom FX");
    let mut author = String::new();
    let mut category = opengp150_core::USER_FX_CAT_OTHER;
    let mut state_bytes: u32 = 256;
    let mut stereo = false;
    let mut params = Vec::new();
    let mut i = 2usize;
    while i < args.len() {
        match args[i].as_str() {
            "--name" if i + 1 < args.len() => {
                name = args[i + 1].clone();
                i += 2;
            }
            "--author" if i + 1 < args.len() => {
                author = args[i + 1].clone();
                i += 2;
            }
            "--category" | "--cat" if i + 1 < args.len() => {
                match opengp150_core::user_fx_cat_from_str(&args[i + 1]) {
                    Some(c) => category = c,
                    None => {
                        eprintln!(
                            "Invalid category '{}'. Valid: pre, wah, dst, amp, nr, cab, eq, mod, dly, rvb, vol, other",
                            args[i + 1]
                        );
                        return 2;
                    }
                }
                i += 2;
            }
            "--state-bytes" if i + 1 < args.len() => {
                match args[i + 1].parse::<u32>() {
                    Ok(v) if v <= opengp150_core::USER_FX_MAX_STATE_BYTES as u32 => state_bytes = v,
                    _ => {
                        eprintln!("Invalid --state-bytes (0..={})", opengp150_core::USER_FX_MAX_STATE_BYTES);
                        return 2;
                    }
                }
                i += 2;
            }
            "--stereo" => {
                stereo = true;
                i += 1;
            }
            "--param" if i + 1 < args.len() => {
                match opengp150::user_fx_pack::parse_param_spec(&args[i + 1]) {
                    Ok(p) => params.push(p),
                    Err(e) => {
                        eprintln!("Invalid --param '{}': {e}", args[i + 1]);
                        return 2;
                    }
                }
                i += 2;
            }
            other => {
                eprintln!("Unknown --pack-fx option: {other}");
                return 2;
            }
        }
    }
    let elf = match std::fs::read(&in_elf) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Failed reading {}: {e}", in_elf.display());
            return 1;
        }
    };
    let opts = opengp150::user_fx_pack::PackFxOptions {
        name,
        author,
        category,
        state_bytes,
        stereo,
        params,
    };
    match opengp150::user_fx_pack::pack_elf_to_ogfx(&elf, &opts) {
        Ok(pkg) => {
            if let Err(e) = std::fs::write(&out_ogfx, &pkg) {
                eprintln!("Failed writing {}: {e}", out_ogfx.display());
                return 1;
            }
            println!(
                "Packed {} -> {} ({} bytes, cat={})",
                in_elf.display(),
                out_ogfx.display(),
                pkg.len(),
                opengp150_core::user_fx_cat_short_name(opts.category)
            );
            0
        }
        Err(e) => {
            eprintln!("Pack error: {e}");
            1
        }
    }
}

fn cmd_inspect_fx(path: PathBuf) -> i32 {
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Failed reading {}: {e}", path.display());
            return 1;
        }
    };
    match opengp150::user_fx_pack::inspect_ogfx(&bytes) {
        Ok(report) => {
            println!("{report}");
            0
        }
        Err(e) => {
            eprintln!("Invalid .ogfx: {e}");
            1
        }
    }
}

fn connect_fx_link(virt: bool) -> Result<TargetLink, String> {
    if virt {
        Ok(TargetLink::Virtual(VirtualFirmware::default()))
    } else {
        cli_connect().map(TargetLink::Hardware)
    }
}

fn cmd_upload_fx(args: &[String]) -> i32 {
    let Some(path) = args.first() else {
        eprintln!("Usage: opengp150 --upload-fx <file.ogfx> [--slot <0..7>] [--category <cat>] [--assign <1..12>] [--virtual]");
        return 2;
    };
    let mut slot: u16 = 0;
    let mut cat_override: Option<u8> = None;
    let mut assign_chain: Option<u8> = None;
    let mut virt = false;
    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--slot" if i + 1 < args.len() => {
                match args[i + 1].parse::<u16>() {
                    Ok(s) if s < opengp150_core::USER_FX_SLOTS as u16 => slot = s,
                    _ => {
                        eprintln!("Invalid --slot (expected 0..7)");
                        return 2;
                    }
                }
                i += 2;
            }
            "--category" | "--cat" if i + 1 < args.len() => {
                match opengp150_core::user_fx_cat_from_str(&args[i + 1]) {
                    Some(c) => cat_override = Some(c),
                    None => {
                        eprintln!("Invalid --category '{}'", args[i + 1]);
                        return 2;
                    }
                }
                i += 2;
            }
            "--assign" if i + 1 < args.len() => {
                match args[i + 1].parse::<u8>() {
                    Ok(c) if (1..=12).contains(&c) => assign_chain = Some(c - 1),
                    _ => {
                        eprintln!("Invalid --assign (expected chain slot 1..12)");
                        return 2;
                    }
                }
                i += 2;
            }
            "--virtual" => {
                virt = true;
                i += 1;
            }
            other => {
                eprintln!("Unknown --upload-fx option: {other}");
                return 2;
            }
        }
    }
    let mut bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Failed reading {path}: {e}");
            return 1;
        }
    };
    if let Some(cat) = cat_override {
        if let Err(e) = opengp150::user_fx_pack::reclassify_ogfx_bytes(&mut bytes, cat) {
            eprintln!("Reclassify failed: {e}");
            return 1;
        }
    }
    let hdr = match opengp150_core::UserFxHeader::validate_package(&bytes) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("Invalid .ogfx: {e}");
            return 1;
        }
    };
    let mut link = match connect_fx_link(virt) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Connect failed: {e}");
            return 1;
        }
    };
    if let Err(e) = link.upload_user_fx(slot, &bytes, |pct, msg| {
        if pct == 0.0 || pct >= 1.0 {
            println!("  [{:3}%] {msg}", (pct * 100.0) as u32);
        }
    }) {
        eprintln!("Upload FX failed: {e}");
        return 1;
    }
    println!(
        "Uploaded '{}' [{}] to User FX Slot #{} ({} B)",
        hdr.name_str(),
        opengp150_core::user_fx_cat_short_name(hdr.category),
        slot,
        bytes.len()
    );
    if let Some(ch) = assign_chain {
        if let Err(e) = link.assign_user_fx(slot as u8, ch) {
            eprintln!("Assign to chain slot {} failed: {e}", ch + 1);
            return 1;
        }
        println!("Assigned User FX Slot #{} to chain slot {}", slot, ch + 1);
    }
    0
}

fn cmd_list_fx(virt: bool) -> i32 {
    let mut link = match connect_fx_link(virt) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Connect failed: {e}");
            return 1;
        }
    };
    match link.list_user_fx() {
        Ok(slots) => {
            for s in slots {
                if s.occupied {
                    let fault = if (s.flags & opengp150_core::OGFX_STATUS_FLAG_FAULTED) != 0 {
                        " [WATCHDOG FAULTED]"
                    } else {
                        ""
                    };
                    let ch = if (s.flags & opengp150_core::OGFX_FLAG_STEREO) != 0 {
                        "stereo"
                    } else {
                        "mono"
                    };
                    println!(
                        "  Slot {}: {} [{}] ({} B code, {} B state, {} params, {}){}",
                        s.slot,
                        s.name_str(),
                        opengp150_core::user_fx_cat_short_name(s.category),
                        s.code_len,
                        s.state_bytes,
                        s.param_count,
                        ch,
                        fault
                    );
                } else {
                    println!("  Slot {}: (Empty)", s.slot);
                }
            }
            0
        }
        Err(e) => {
            eprintln!("List FX failed: {e}");
            1
        }
    }
}

fn cmd_classify_fx(slot: u8, cat_s: &str) -> i32 {
    let Some(cat) = opengp150_core::user_fx_cat_from_str(cat_s) else {
        eprintln!(
            "Invalid category '{cat_s}'. Valid: pre, wah, dst, amp, nr, cab, eq, mod, dly, rvb, vol, other"
        );
        return 2;
    };
    let mut link = match connect_fx_link(false) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Connect failed: {e}");
            return 1;
        }
    };
    match link.classify_user_fx(slot, cat) {
        Ok(s) => {
            println!(
                "Slot {} '{}' re-classified as [{}]",
                s.slot,
                s.name_str(),
                opengp150_core::user_fx_cat_short_name(s.category)
            );
            0
        }
        Err(e) => {
            eprintln!("Classify FX failed: {e}");
            1
        }
    }
}

fn cmd_assign_fx(slot: u8, chain_0based: u8) -> i32 {
    let mut link = match connect_fx_link(false) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Connect failed: {e}");
            return 1;
        }
    };
    match link.assign_user_fx(slot, chain_0based) {
        Ok(s) => {
            println!(
                "Assigned Slot {} '{}' [{}] -> Chain Slot {}",
                s.slot,
                s.name_str(),
                opengp150_core::user_fx_cat_short_name(s.category),
                chain_0based + 1
            );
            0
        }
        Err(e) => {
            eprintln!("Assign FX failed: {e}");
            1
        }
    }
}

fn cmd_delete_fx(slot: u8) -> i32 {
    let mut link = match connect_fx_link(false) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Connect failed: {e}");
            return 1;
        }
    };
    match link.delete_user_fx(slot) {
        Ok(_) => {
            println!("Deleted User FX Slot {slot}");
            0
        }
        Err(e) => {
            eprintln!("Delete FX failed: {e}");
            1
        }
    }
}

fn cmd_recover_fcb(custom_path: Option<PathBuf>) -> i32 {
    let custom_bytes = match custom_path {
        Some(ref p) => match std::fs::read(p) {
            Ok(b) => Some(b),
            Err(e) => {
                eprintln!("Failed reading {}: {e}", p.display());
                return 1;
            }
        },
        None => None,
    };
    println!("Scanning for NXP ROM SDP device (`SE Blank RT Family`, 1FC9:0135)...");
    match opengp150::sdp::recover_fcb_via_sdp(custom_bytes.as_deref()) {
        Ok(rep) => {
            println!(
                "SDP HAB={:02X?} SBMR1={} SBMR2={} uploaded={} B -> jumped to 0x20208000",
                rep.hab_status,
                rep.sbmr1.map_or("?".into(), |v| format!("0x{v:08X}")),
                rep.sbmr2.map_or("?".into(), |v| format!("0x{v:08X}")),
                rep.payload_bytes,
            );
            println!("Waiting for GP-150 bootloader to reboot into Firmware Update screen...");
            for _ in 0..25 {
                std::thread::sleep(std::time::Duration::from_millis(200));
                if let Ok(ports) = discover_ports()
                    && ports.iter().any(|p| p.is_gp150)
                {
                    println!("GP-150 USB-MIDI detected! Pedal is ready to flash.");
                    return 0;
                }
            }
            println!(
                "Recovery payload launched cleanly. Check the GP-150 LCD for Firmware Update mode (or power-cycle once)."
            );
            0
        }
        Err(e) => {
            eprintln!("FCB recovery failed: {e}");
            1
        }
    }
}

fn cmd_sdp_flash_inspect(custom_path: Option<PathBuf>) -> i32 {
    let custom_bytes = match custom_path {
        Some(ref p) => match std::fs::read(p) {
            Ok(b) => Some(b),
            Err(e) => {
                eprintln!("Failed reading {}: {e}", p.display());
                return 1;
            }
        },
        None => None,
    };
    println!("Inspecting flash via RAM flash-loader (read-only)...");
    match opengp150::sdp::sdp_flash_inspect(custom_bytes.as_deref()) {
        Ok(rep) => {
            if let Some(ref sdp) = rep.sdp {
                println!(
                    "SDP HAB={:02X?} SBMR1={} SBMR2={} uploaded={} B",
                    sdp.hab_status,
                    sdp.sbmr1.map_or("?".into(), |v| format!("0x{v:08X}")),
                    sdp.sbmr2.map_or("?".into(), |v| format!("0x{v:08X}")),
                    sdp.payload_bytes,
                );
            }
            println!("{}", rep.format_protection_summary());
            0
        }
        Err(e) => {
            eprintln!("SDP flash inspect failed: {e}");
            1
        }
    }
}

fn cmd_sdp_flash_unlock(args: &[String]) -> i32 {
    let mut target_sr3: Option<u8> = None;
    let mut reboot_bl = false;
    let mut custom_path: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--reboot-bl" => reboot_bl = true,
            "--sr3" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("--sr3 requires a hex byte value (e.g. 0x60)");
                    return 2;
                };
                let parsed = u8::from_str_radix(val.trim_start_matches("0x").trim_start_matches("0X"), 16);
                match parsed {
                    Ok(v) => target_sr3 = Some(v),
                    Err(e) => {
                        eprintln!("Invalid --sr3 hex byte '{val}': {e}");
                        return 2;
                    }
                }
                i += 1;
            }
            other => custom_path = Some(PathBuf::from(other)),
        }
        i += 1;
    }
    let custom_bytes = match custom_path {
        Some(ref p) => match std::fs::read(p) {
            Ok(b) => Some(b),
            Err(e) => {
                eprintln!("Failed reading {}: {e}", p.display());
                return 1;
            }
        },
        None => None,
    };
    match opengp150::sdp::sdp_flash_unlock_and_test(custom_bytes.as_deref(), target_sr3, reboot_bl) {
        Ok(rep) => {
            println!(
                "SR cleared={} before=[SR1=0x{:02X} SR2=0x{:02X} SR3=0x{:02X}] after=[SR1=0x{:02X} SR2=0x{:02X} SR3=0x{:02X}]",
                rep.sr_cleared,
                rep.before_sr[0],
                rep.before_sr[1],
                rep.before_sr[2],
                rep.after_sr[0],
                rep.after_sr[1],
                rep.after_sr[2],
            );
            println!(
                "Sector 0x38000 test: all_ok={} erase_ok={} prog_ok={} 0x03_ok={} 0x0B_ok={} 0x6B_ok={} head={:02X?} reboot_bl={}",
                rep.sector_test_ok,
                rep.erase_ok,
                rep.prog_ok,
                rep.read03_ok,
                rep.read0b_ok,
                rep.read6b_ok,
                rep.read03_head,
                rep.rebooted_to_bootloader,
            );
            if rep.sr_cleared && rep.sector_test_ok { 0 } else { 1 }
        }
        Err(e) => {
            eprintln!("SDP flash unlock/test failed: {e}");
            1
        }
    }
}

fn cmd_inspect_whitebox(arg: &str) -> i32 {
    let report = if let Some(amp_id) = parse_builtin_amp_name(arg) {
        inspect_builtin_whitebox(amp_id as usize)
    } else {
        let bytes = match std::fs::read(arg) {
            Ok(b) => b,
            Err(e) => {
                eprintln!(
                    "Failed reading '{arg}': {e}\nHint: pass a built-in amp name (dblcal, chim30, stk800, ct120, sol100, trdch1..3) or path to an .amp/.wbx/.json file."
                );
                return 1;
            }
        };
        let owbx = match prepare_whitebox_effect(&bytes) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("Whitebox parse failed for '{arg}': {e}");
                return 1;
            }
        };
        let Some(spec) = WhiteboxSpec::decode(&owbx) else {
            eprintln!("Failed decoding OWBX payload for '{arg}'");
            return 1;
        };
        inspect_custom_whitebox(&spec)
    };

    println!("Whitebox Circuit Inspector: {}", report.title);
    println!(
        "  Topology:   {}\n  Rate / OS:  48 kHz / {}x oversampled ({} samples/block)\n  DSP Budget: {} cycles / 800,000 ({:.1}% of Cortex-M7F @ 600 MHz)",
        report.topology,
        report.oversampling,
        64,
        report.est_total_cycles_64,
        report.est_cpu_pct
    );
    println!(
        "  {:<2} {:<30} {:<26} {:<44} {:<34} {:>7}",
        "#", "Stage", "Primitive", "Components", "Derived fc / Bias", "M7F Cyc"
    );
    for st in &report.stages {
        println!(
            "  {:<2} {:<30} {:<26} {:<44} {:<34} {:>7}",
            st.index, st.name, st.primitive, st.components, st.fc_or_bias, st.est_cycles_64
        );
    }
    0
}

fn cmd_switch_stress(iterations: usize) -> i32 {
    let mut link = match cli_connect() {
        Ok(l) => TargetLink::Hardware(l),
        Err(e) => {
            eprintln!("Connect failed: {e}");
            return 1;
        }
    };
    let orig_preset = match link.read_preset(None) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Failed reading initial preset: {e}");
            return 1;
        }
    };
    let orig_slot = normalize_preset_slot(orig_preset.slot);
    let orig_nam_on = orig_preset.modules[3].enabled;
    let orig_amp_on = orig_preset.modules[4].enabled;

    // Probe slots 1..=8 to find a real NAM preset and a non-NAM preset if present.
    let mut nam_slot = None;
    let mut non_nam_slot = None;
    for slot in 1..=8u16 {
        if let Ok(p) = link.read_preset(Some(slot)) {
            let uses_nam = p.modules[3].enabled && !opengp150_core::is_effect_empty(p.modules[3].effect_id);
            if uses_nam && nam_slot.is_none() {
                nam_slot = Some(slot);
            } else if !uses_nam && non_nam_slot.is_none() {
                non_nam_slot = Some(slot);
            }
            if nam_slot.is_some() && non_nam_slot.is_some() {
                break;
            }
        }
    }
    let _ = link.read_preset(Some(orig_slot));
    std::thread::sleep(std::time::Duration::from_millis(80));

    let d_before = match link.audio_hw_diag() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("audio_hw_diag before failed: {e}");
            return 1;
        }
    };
    let rec_before = d_before[1];
    println!(
        "Switch stress start: iterations={iterations} orig_slot={orig_slot} nam_slot={nam_slot:?} non_nam_slot={non_nam_slot:?} rec_before={rec_before}"
    );

    let mut max_cpu = 0.0f32;
    let mut nam_seen_on = 0usize;
    let mut nam_seen_off = 0usize;
    for i in 0..iterations {
        let want_nam = (i % 2) == 0;
        if let (Some(ns), Some(ws)) = (nam_slot, non_nam_slot) {
            let target = if want_nam { ns } else { ws };
            if let Err(e) = link.read_preset(Some(target)) {
                eprintln!("iter {i}: read_preset({target}) failed: {e}");
                return 1;
            }
        } else {
            // Toggle NAM slot 3 <-> Whitebox AMP slot 4 directly on current preset (without saving to flash)
            if want_nam {
                let _ = link.set_fx_power(4, false);
                let _ = link.select_fx(3, opengp150_core::effect_id_for_model(3, 0));
                let _ = link.set_fx_power(3, true);
            } else {
                let _ = link.set_fx_power(3, false);
                let _ = link.set_fx_power(4, true);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(95));
        if let Ok(t) = link.custom_telemetry() {
            if t.dsp_load_pct > max_cpu {
                max_cpu = t.dsp_load_pct;
            }
            if t.nam_active {
                nam_seen_on += 1;
            } else {
                nam_seen_off += 1;
            }
        }
    }

    // Restore original preset cleanly
    let _ = link.read_preset(Some(orig_slot));
    if nam_slot.is_none() || non_nam_slot.is_none() {
        let _ = link.set_fx_power(3, orig_nam_on);
        let _ = link.set_fx_power(4, orig_amp_on);
    }
    std::thread::sleep(std::time::Duration::from_millis(80));

    let d_after = match link.audio_hw_diag() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("audio_hw_diag after failed: {e}");
            return 1;
        }
    };
    let rec_after = d_after[1];
    print_audio_hw_diag(&d_after);
    if let Ok(nd) = link.read_nam_diag() {
        print_nam_diag(&nd, rec_after, max_cpu);
    }
    let rec_delta = rec_after.wrapping_sub(rec_before);
    println!(
        "Switch stress result: {iterations} switches complete | nam_on={nam_seen_on} nam_off={nam_seen_off} | max_cpu={max_cpu:.1}% | rec_before={rec_before} rec_after={rec_after} (delta={rec_delta})"
    );
    if rec_delta == 0 {
        println!("PASS: Zero SAI/eDMA recoveries across {iterations} rapid NAM <-> non-NAM switches.");
        0
    } else {
        eprintln!("FAIL: {rec_delta} SAI/eDMA recoveries occurred during switch stress!");
        1
    }
}

fn main() {
    let mut args: Vec<String> = Vec::new();
    for a in std::env::args().skip(1) {
        if a == "--ble" {
            CLI_USE_BLE.store(true, Ordering::Relaxed);
        } else {
            args.push(a);
        }
    }
    if let Some(first) = args.first() {
        let code = match first.as_str() {
            "-h" | "--help" => {
                print_help();
                0
            }
            "--factory-reset" => {
                let scope_arg = args.get(1).map(|s| s.to_ascii_lowercase());
                let scope = match scope_arg.as_deref() {
                    Some("global") => 0u8,
                    Some("patches") => 1u8,
                    Some("all") => 2u8,
                    _ => {
                        eprintln!("Usage: opengp150 --factory-reset <global|patches|all>");
                        process::exit(2);
                    }
                };
                match cli_connect() {
                    Ok(l) => {
                        let mut link = TargetLink::Hardware(l);
                        match link.factory_reset(scope) {
                            Ok(()) => {
                                println!("Factory reset ({}) complete.", scope_arg.as_deref().unwrap_or("all"));
                                0
                            }
                            Err(e) => {
                                eprintln!("Factory reset failed: {e}");
                                1
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("Failed to connect to GP-150: {e}");
                        1
                    }
                }
            }
            "--emu-snapshot" => {
                let Some(screen) = args.get(1) else {
                    eprintln!("Usage: opengp150 --emu-snapshot <home|simplified|fx_grid|fx_edit_knobs|stomp|params|chain|global|setlist|rhythm|looper|tuner|tuner_fs|custom_lcd|custom_fx_edit|custom_stomp|autotrim> <out.png>");
                    process::exit(2);
                };
                let Some(out_path) = args.get(2) else {
                    eprintln!("Usage: opengp150 --emu-snapshot <home|simplified|fx_grid|fx_edit_knobs|stomp|params|chain|global|setlist|rhythm|looper|tuner|tuner_fs|custom_lcd|custom_fx_edit|custom_stomp|autotrim> <out.png>");
                    process::exit(2);
                };
                match opengp150::emulator::run_headless_page_screenshot(screen, out_path) {
                    Ok(()) => 0,
                    Err(e) => {
                        eprintln!("Emulator snapshot error: {e}");
                        1
                    }
                }
            }
            "--emulator" => {
                if let Some(pos) = args.iter().position(|a| a == "--headless-screenshot") {
                    let Some(out_path) = args.get(pos + 1) else {
                        eprintln!("--headless-screenshot requires <output.png>");
                        process::exit(2);
                    };
                    match opengp150::emulator::run_headless_screenshot(out_path) {
                        Ok(()) => 0,
                        Err(e) => {
                            eprintln!("Emulator screenshot error: {e}");
                            1
                        }
                    }
                } else {
                    match opengp150::emulator::run_emulator_gui() {
                        Ok(()) => 0,
                        Err(e) => {
                            eprintln!("Emulator error: {e}");
                            1
                        }
                    }
                }
            }
            "--headless-screenshot" => {
                let Some(out_path) = args.get(1) else {
                    eprintln!("--headless-screenshot requires <output.png>");
                    process::exit(2);
                };
                match opengp150::emulator::run_headless_screenshot(out_path) {
                    Ok(()) => 0,
                    Err(e) => {
                        eprintln!("Emulator screenshot error: {e}");
                        1
                    }
                }
            }
            "--desktop-qa-shots" => {
                let Some(out_dir) = args.get(1) else {
                    eprintln!("--desktop-qa-shots requires <output_dir>");
                    process::exit(2);
                };
                match opengp150::ui::launch_suite_gui_with_qa_shots(out_dir) {
                    Ok(()) => 0,
                    Err(e) => {
                        eprintln!("Desktop QA capture error: {e}");
                        1
                    }
                }
            }
            "--ports" => cmd_ports(),
            "--scan-ble" => cmd_scan_ble(),
            "--flash-diag" => cmd_flash_diag(),
            "--audio-diag" => cmd_audio_diag(),
            "--fault-diag" => cmd_fault_diag(),
            "--clear-fault" => cmd_clear_fault(),
            "--reboot" => cmd_reboot(),
            "--midi-diag" => cmd_midi_diag(),
            "--send-midi" => {
                if args.len() < 2 {
                    eprintln!("--send-midi requires hex bytes (e.g. \"C0 01\" or \"B0 14 7F\")");
                    process::exit(2);
                }
                cmd_send_midi(&args[1..])
            }
            "--ext-jack" => {
                let Some(val) = args.get(1).and_then(|s| s.parse::<u8>().ok()).filter(|&v| v <= 2) else {
                    eprintln!("--ext-jack requires <0|1|2> (0=DualFS, 1=ExtEXP, 2=TRSMidi)");
                    process::exit(2);
                };
                cmd_ext_jack(val)
            }
            "--switch-stress" => {
                let count = args.get(1).and_then(|s| s.parse::<usize>().ok()).unwrap_or(24);
                cmd_switch_stress(count.clamp(2, 100))
            }
            "--bt" => {
                let Some(arg) = args.get(1).map(|s| s.to_ascii_lowercase()) else {
                    eprintln!("--bt requires <on|off>");
                    process::exit(2);
                };
                let enabled = match arg.as_str() {
                    "on" | "1" | "true" => true,
                    "off" | "0" | "false" => false,
                    _ => {
                        eprintln!("--bt expects <on|off>, got '{arg}'");
                        process::exit(2);
                    }
                };
                cmd_bt(enabled)
            }
            "--cpu-mode" => {
                let Some(mode) = args.get(1).and_then(|s| s.parse::<u8>().ok()).filter(|&v| v <= 5) else {
                    eprintln!("--cpu-mode requires <0..5>");
                    process::exit(2);
                };
                match cli_connect().map(TargetLink::Hardware) {
                    Ok(mut link) => match link.get_global().and_then(|mut g| {
                        g.cpu_mode = mode;
                        link.set_global(&g)
                    }) {
                        Ok(g) => {
                            println!("CPU mode -> {} (ok)", g.cpu_mode);
                            0
                        }
                        Err(e) => {
                            eprintln!("CPU mode error: {e}");
                            1
                        }
                    },
                    Err(e) => {
                        eprintln!("Connect failed: {e}");
                        1
                    }
                }
            }
            "--scene" => {
                let Some(sc) = args.get(1).and_then(|s| s.parse::<u8>().ok()).filter(|&v| (1..=4).contains(&v)) else {
                    eprintln!("--scene requires <1..4>");
                    process::exit(2);
                };
                match cli_connect().map(TargetLink::Hardware) {
                    Ok(mut link) => match link.select_scene(sc - 1) {
                        Ok(s) => {
                            println!("Active scene -> S{}", s.active_scene + 1);
                            0
                        }
                        Err(e) => {
                            eprintln!("Scene switch error: {e}");
                            1
                        }
                    },
                    Err(e) => {
                        eprintln!("Connect failed: {e}");
                        1
                    }
                }
            }
            "--looper" => {
                let cmd = args.get(1).map(|s| s.to_ascii_lowercase()).unwrap_or_else(|| "status".to_string());
                match cli_connect().map(TargetLink::Hardware) {
                    Ok(mut link) => {
                        let res = match cmd.as_str() {
                            "rec" | "play" | "odub" | "toggle" => link.looper_action(0),
                            "stop" => link.looper_action(1),
                            "undo" => link.looper_action(2),
                            "clear" => link.looper_action(3),
                            "pre" => link.get_looper_status().and_then(|l| link.set_looper_config(l.level_pct, l.feedback_pct, false)),
                            "post" => link.get_looper_status().and_then(|l| link.set_looper_config(l.level_pct, l.feedback_pct, true)),
                            _ => link.get_looper_status(),
                        };
                        match res {
                            Ok(l) => {
                                println!(
                                    "Looper: state={:?} post_fx={} pos={}ms len={}ms max={}ms undo={} stereo_hw={} lvl={}% fdbk={}%",
                                    l.state, l.post_fx, l.pos_ms, l.len_ms, l.max_ms, l.undo_avail, l.stereo_hw, l.level_pct, l.feedback_pct
                                );
                                0
                            }
                            Err(e) => {
                                eprintln!("Looper cmd error: {e}");
                                1
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("Connect failed: {e}");
                        1
                    }
                }
            }
            "--inspect-whitebox" => {
                let Some(arg) = args.get(1) else {
                    eprintln!(
                        "--inspect-whitebox requires a built-in amp name (dblcal, chim30, stk800, ct120, sol100, trdch1..3) or .amp path"
                    );
                    process::exit(2);
                };
                cmd_inspect_whitebox(arg)
            }
            "--probe" => {
                let slot = args.get(1).and_then(|s| s.parse::<u16>().ok());
                cmd_probe(slot)
            }
            "--inspect-fw" => {
                let Some(fw) = args.get(1) else {
                    eprintln!("--inspect-fw requires a path to an HTFW .bin file");
                    process::exit(2);
                };
                let unpack = args.get(2).map(PathBuf::from);
                cmd_inspect_fw(PathBuf::from(fw), unpack)
            }
            "--verify-fw" => {
                let Some(fw) = args.get(1) else {
                    eprintln!("--verify-fw requires a path to an HTFW .bin file");
                    process::exit(2);
                };
                cmd_verify_fw(PathBuf::from(fw))
            }
            "--pack-fw" => {
                let (Some(elf), Some(out)) = (args.get(1), args.get(2)) else {
                    eprintln!("--pack-fw requires <elf_path> <out_bin_path>");
                    process::exit(2);
                };
                cmd_pack_fw(PathBuf::from(elf), PathBuf::from(out))
            }
            "--flash-fw" => {
                let Some(fw) = args.get(1) else {
                    eprintln!("--flash-fw requires <fw_bin_path> [--virtual]");
                    process::exit(2);
                };
                let virt = args.get(2).map(|s| s == "--virtual").unwrap_or(false);
                cmd_flash_fw(PathBuf::from(fw), virt)
            }
            "--recover-fcb" => {
                let custom = args.get(1).map(PathBuf::from);
                cmd_recover_fcb(custom)
            }
            "--sdp-flash-inspect" => {
                let custom = args.get(1).map(PathBuf::from);
                cmd_sdp_flash_inspect(custom)
            }
            "--sdp-flash-unlock" => cmd_sdp_flash_unlock(&args[1..]),
            "--pack-fx" => cmd_pack_fx(&args[1..]),
            "--inspect-fx" => {
                let Some(path) = args.get(1) else {
                    eprintln!("Usage: opengp150 --inspect-fx <file.ogfx>");
                    process::exit(2);
                };
                cmd_inspect_fx(PathBuf::from(path))
            }
            "--upload-fx" => cmd_upload_fx(&args[1..]),
            "--list-fx" => {
                let virt = args.iter().any(|a| a == "--virtual");
                cmd_list_fx(virt)
            }
            "--classify-fx" => {
                let (Some(slot_s), Some(cat_s)) = (args.get(1), args.get(2)) else {
                    eprintln!("Usage: opengp150 --classify-fx <slot 0..7> <pre|wah|dst|amp|nr|cab|eq|mod|dly|rvb|vol|other>");
                    process::exit(2);
                };
                let Ok(slot) = slot_s.parse::<u8>() else {
                    eprintln!("Invalid slot: {slot_s} (expected 0..7)");
                    process::exit(2);
                };
                cmd_classify_fx(slot, cat_s)
            }
            "--assign-fx" => {
                let (Some(slot_s), Some(ch_s)) = (args.get(1), args.get(2)) else {
                    eprintln!("Usage: opengp150 --assign-fx <slot 0..7> <chain_slot 1..12>");
                    process::exit(2);
                };
                let (Ok(slot), Ok(ch)) = (slot_s.parse::<u8>(), ch_s.parse::<u8>()) else {
                    eprintln!("Invalid numeric slot/chain argument");
                    process::exit(2);
                };
                if !(1..=12).contains(&ch) {
                    eprintln!("Chain slot must be in 1..=12");
                    process::exit(2);
                }
                cmd_assign_fx(slot, ch - 1)
            }
            "--delete-fx" => {
                let Some(slot) = args.get(1).and_then(|s| s.parse::<u8>().ok()) else {
                    eprintln!("Usage: opengp150 --delete-fx <slot 0..7>");
                    process::exit(2);
                };
                cmd_delete_fx(slot)
            }
            other => {
                eprintln!("Unknown argument: {other}\n");
                print_help();
                2
            }
        };
        process::exit(code);
    }

    if let Err(e) = launch_suite_gui() {
        eprintln!("Failed to start OpenGP150 UI: {e}");
        process::exit(1);
    }
}
