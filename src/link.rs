// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 — Unified hardware USB-MIDI & OpenGP150-FW virtual engine transport.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use opengp150_core::fw_node::{FwNode, FwSysExReceiver};
use opengp150_core::{
    CMD_CUSTOM_LCD_LAYOUT, CMD_CUSTOM_SCENE_SYNC, CustomLcdLayout, SceneSyncEvent,
};

use crate::ble::BleMidiTransport;
use crate::firmware::FirmwarePackage;
use crate::model::{Preset, SlotEntry, create_import_record, parse_slot_entries};
use crate::protocol::{
    AudioEngineConfig, BULK_OP_ABORT, BULK_OP_CHUNK, BULK_OP_COMMIT, BULK_OP_START,
    BULK_OP_STATUS, BulkError, BulkState, BulkStatus, BulkTarget, CMD_CHAIN_ORDER,
    CMD_CUSTOM_AUDIO_CFG, CMD_CUSTOM_AUDIO_DIAG, CMD_CUSTOM_BT_DIAG, CMD_CUSTOM_BULK_XFER,
    CMD_CUSTOM_CTRL_MAP, CMD_CUSTOM_DRUM, CMD_CUSTOM_DSP_TEST, CMD_CUSTOM_EXT_DIAG,
    CMD_CUSTOM_FACTORY_RESET, CMD_CUSTOM_FL_INSPECT, CMD_CUSTOM_FW_STATUS, CMD_CUSTOM_GLOBAL,
    CMD_CUSTOM_INFO, CMD_CUSTOM_LOOPER, CMD_CUSTOM_MIDI_CC_MAP, CMD_CUSTOM_MIDI_DIAG,
    CMD_CUSTOM_MIDI_STOMP, CMD_CUSTOM_NAM_DIAG, CMD_CUSTOM_PRESET_NAMES, CMD_CUSTOM_SCENES,
    CMD_CUSTOM_SLOT_NAMES, CMD_CUSTOM_SLOT_ROUTES, CMD_CUSTOM_TELEMETRY, CMD_CUSTOM_TUNER,
    CMD_CUSTOM_WHITEBOX, CMD_FX_PARAM, CMD_FX_POWER, CMD_FX_SELECT, CMD_MODE2_FW_BLOCK,
    CMD_MODE2_FW_CLOSE, CMD_MODE2_FW_FINISH, CMD_MODE2_FW_HEAD, CMD_MODE2_FW_SPEC,
    CMD_MODE2_FW_VERIFY, CMD_PRESET_READ, CMD_PRESET_RENAME, CMD_PRESET_SAVE, CMD_SESSION_OPEN,
    ControlFrame, CustomDspTestReport, CustomExtDiag, CustomFwInfo, CustomNamDiag, CustomTelemetry,
    DrumState, FRAME_SIZE_DEFAULT, FwUpdateStatus, GlobalSettings, HTFW_MAX_RETRIES,
    HTFW_NIBBLE_CHUNK, LibraryKind, LooperStatus, MIDI_CC_MAP_COUNT, MODE2_FW_BLOCK_SIZE,
    MidiCcParamMap, MidiDiagSnapshot, MidiLearnState, OWBX_WIRE_LEN, PRESET_SCENES_WIRE_LEN,
    Packet, Parser, PresetControlMap, PresetScenes, RxEvent, STOMP_SLOT_COUNT, StompAssign,
    TunerState, WhiteboxSpec, ack_sysex, build_chain_order, build_custom_dsp_test, build_fx_param,
    build_fx_power, build_fx_select, build_htfw_region_start, build_mode2_fw_block,
    build_mode2_fw_head, build_mode2_region_spec, build_preset_read, build_preset_rename,
    build_preset_save, build_slots_read, build_syn_ack_sysex, build_syn_sysex, crc16_modbus,
    crc32_ieee, encode_custom_write, encode_ht_midi_frame, frames, parse_ht_midi_ack, to_sysex,
    validate_mode2_step_reply,
};

fn decode_stomp_reply(bytes: &[u8]) -> Option<(u8, [StompAssign; STOMP_SLOT_COUNT])> {
    if bytes.len() < 1 + STOMP_SLOT_COUNT * StompAssign::WIRE_LEN {
        return None;
    }
    let fs_mode = bytes[0].min(4);
    let mut stomps = [StompAssign::zeroed(); STOMP_SLOT_COUNT];
    for (i, s) in stomps.iter_mut().enumerate() {
        let off = 1 + i * StompAssign::WIRE_LEN;
        *s = StompAssign::decode(&bytes[off..off + StompAssign::WIRE_LEN])?;
    }
    Some((fs_mode, stomps))
}

fn decode_cc_map_reply(
    bytes: &[u8],
) -> Option<(MidiLearnState, [MidiCcParamMap; MIDI_CC_MAP_COUNT])> {
    if bytes.len() < MidiLearnState::WIRE_LEN + MIDI_CC_MAP_COUNT * MidiCcParamMap::WIRE_LEN {
        return None;
    }
    let learn = MidiLearnState::decode(&bytes[..MidiLearnState::WIRE_LEN])?;
    let mut maps = [MidiCcParamMap::zeroed(); MIDI_CC_MAP_COUNT];
    for (i, m) in maps.iter_mut().enumerate() {
        let off = MidiLearnState::WIRE_LEN + i * MidiCcParamMap::WIRE_LEN;
        *m = MidiCcParamMap::decode(&bytes[off..off + MidiCcParamMap::WIRE_LEN])?;
    }
    Some((learn, maps))
}

#[derive(Debug, Clone)]
pub struct PortPair {
    pub display_name: String,
    pub in_index: usize,
    pub out_index: usize,
    pub is_gp150: bool,
}

/// True for any port name the stock Valeton GP-150 or OpenGP150 firmware can enumerate under
/// (case-insensitive: "GP-150", "GP150", "OpenGP150", "Valeton GP-150 MIDI" ...).
pub fn looks_like_gp150(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["gp-1", "gp1", "opengp", "open gp", "valeton"].iter().any(|k| n.contains(k))
}

/// Normalizes CoreMIDI/ALSA/WinMM port names so that "GP-150 MIDI In" and "GP-150 MIDI Out" match.
fn port_key(name: &str) -> String {
    let mut n = name.to_ascii_lowercase();
    for w in [" midi input", " midi output", " midi in", " midi out", " input", " output", " in", " out"] {
        if let Some(stripped) = n.strip_suffix(w) {
            n = stripped.to_string();
        }
    }
    n.trim().to_string()
}

pub fn discover_ports() -> Result<Vec<PortPair>, String> {
    let mut midi_in =
        MidiInput::new("opengp150-scan-in").map_err(|e| format!("MIDI input init failed: {e}"))?;
    midi_in.ignore(Ignore::None);
    let midi_out =
        MidiOutput::new("opengp150-scan-out").map_err(|e| format!("MIDI output init failed: {e}"))?;

    let in_ports = midi_in.ports();
    let out_ports = midi_out.ports();

    let in_names: Vec<String> = in_ports
        .iter()
        .map(|p| midi_in.port_name(p).unwrap_or_default())
        .collect();
    let mut pairs = Vec::new();
    for (out_idx, out_port) in out_ports.iter().enumerate() {
        let out_name = midi_out.port_name(out_port).unwrap_or_default();
        let out_key = port_key(&out_name);
        let in_idx = in_names
            .iter()
            .position(|n| *n == out_name)
            .or_else(|| in_names.iter().position(|n| port_key(n) == out_key && !out_key.is_empty()))
            .or_else(|| {
                in_names
                    .iter()
                    .position(|n| looks_like_gp150(n) && looks_like_gp150(&out_name))
            })
            // A lone input + lone output is unambiguously the same device.
            .or_else(|| (in_ports.len() == 1 && out_ports.len() == 1).then_some(0));
        if let Some(in_idx) = in_idx {
            pairs.push(PortPair {
                is_gp150: looks_like_gp150(&out_name) || looks_like_gp150(&in_names[in_idx]),
                display_name: out_name,
                in_index: in_idx,
                out_index: out_idx,
            });
        }
    }
    pairs.sort_by_key(|p| !p.is_gp150);
    Ok(pairs)
}

enum LinkTransport {
    UsbMidi {
        _in_conn: MidiInputConnection<()>,
        out_conn: MidiOutputConnection,
    },
    BleGatt(BleMidiTransport),
}

impl LinkTransport {
    fn is_ble(&self) -> bool {
        matches!(self, Self::BleGatt(_))
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        match self {
            Self::UsbMidi { out_conn, .. } => out_conn
                .send(bytes)
                .map_err(|e| format!("MIDI send error: {e}")),
            Self::BleGatt(ble) => ble.send_raw(bytes),
        }
    }

    fn send_nonblocking(&mut self, bytes: &[u8]) -> Result<(), String> {
        match self {
            Self::UsbMidi { out_conn, .. } => out_conn
                .send(bytes)
                .map_err(|e| format!("MIDI send error: {e}")),
            Self::BleGatt(ble) => ble.send_raw_nonblocking(bytes),
        }
    }
}

fn send_syn_ack(transport: &mut LinkTransport, trace_midi: bool) {
    let syn_ack = build_syn_ack_sysex(0x02);
    if trace_midi {
        eprintln!("[MIDI TX SYN-ACK {}B] {:02x?}", syn_ack.len(), syn_ack);
    }
    let _ = transport.send(&syn_ack);
}

#[cfg(target_os = "macos")]
fn pump_os_midi_events(wait: Duration) {
    use std::ffi::c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFRunLoopDefaultMode: *const c_void;
        fn CFRunLoopRunInMode(
            mode: *const c_void,
            seconds: f64,
            return_after_source_handled: u8,
        ) -> i32;
    }
    let end = Instant::now() + wait;
    while Instant::now() < end {
        let step = end.saturating_duration_since(Instant::now()).as_secs_f64().min(0.05);
        if step <= 0.0 {
            break;
        }
        unsafe {
            let _ = CFRunLoopRunInMode(kCFRunLoopDefaultMode, step, 0);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(not(target_os = "macos"))]
fn pump_os_midi_events(wait: Duration) {
    std::thread::sleep(wait);
}

/// Encodes and transmits SysEx frames starting at `start_seq`, pacing multi-frame
/// bursts so neither USB-MIDI nor JieLi BLE-MIDI RX rings are overrun during uploads.
fn send_sysex_frames_with_progress(
    transport: &mut LinkTransport,
    raw_frames: &[Vec<u8>],
    start_seq: usize,
    cmd: u32,
    kind_tag: &str,
    trace_midi: bool,
    mut on_frame: impl FnMut(usize, usize),
) -> Result<(), String> {
    let total = raw_frames.len();
    let ble = transport.is_ble();
    for (offset, f) in raw_frames.iter().skip(start_seq).enumerate() {
        let sysex = to_sysex(f)?;
        if trace_midi {
            eprintln!(
                "[MIDI TX {kind_tag} cmd=0x{cmd:05x} seq={} {}B]",
                start_seq + offset,
                sysex.len()
            );
        }
        transport.send(&sysex)?;
        on_frame(start_seq + offset + 1, total);
        if total > 1 && start_seq + offset + 1 < total {
            std::thread::sleep(if ble {
                if total > 4 {
                    Duration::from_millis(12)
                } else {
                    Duration::from_millis(4)
                }
            } else {
                Duration::from_micros(800)
            });
        }
    }
    if total > 1 {
        std::thread::sleep(if ble {
            Duration::from_millis(5)
        } else {
            Duration::from_millis(2)
        });
    }
    Ok(())
}

fn send_sysex_frames(
    transport: &mut LinkTransport,
    raw_frames: &[Vec<u8>],
    start_seq: usize,
    cmd: u32,
    kind_tag: &str,
    trace_midi: bool,
) -> Result<(), String> {
    send_sysex_frames_with_progress(transport, raw_frames, start_seq, cmd, kind_tag, trace_midi, |_, _| {})
}

/// Physical USB-MIDI or Bluetooth LE MIDI hardware link to a GP-150 running original or OpenGP150 custom firmware.
pub struct Link {
    pub port_name: String,
    /// Value returned in `CMD_SESSION_OPEN` reply byte 4 (`Some(0)` = Stock Bootloader, `Some(1)` = App).
    pub session_mode: Option<u8>,
    transport: LinkTransport,
    rx: Receiver<Result<RxEvent, String>>,
    next_tag: u8,
    last_rx_tag: Arc<AtomicU8>,
    pending_scene_syncs: Vec<SceneSyncEvent>,
}

impl Link {
    pub fn is_ble(&self) -> bool {
        self.transport.is_ble()
    }

    pub fn connect(port_filter: Option<&str>) -> Result<Self, String> {
        Self::connect_with_timeout(port_filter, Duration::from_millis(2000))
    }

    /// Connects wirelessly over Bluetooth LE MIDI (`GP-150 BLE` via CoreBluetooth / WinRT / BlueZ).
    pub fn connect_ble(device_filter: Option<&str>) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let last_rx_tag = Arc::new(AtomicU8::new(0));
        let ble = BleMidiTransport::connect(device_filter, tx, Arc::clone(&last_rx_tag))?;
        let name = ble.device_name.clone();
        Self::from_transport(
            name,
            LinkTransport::BleGatt(ble),
            rx,
            last_rx_tag,
            Duration::from_millis(4000),
        )
    }

    fn connect_with_timeout(port_filter: Option<&str>, session_timeout: Duration) -> Result<Self, String> {
        let ports = discover_ports()?;
        let chosen = if let Some(filter) = port_filter {
            ports
                .into_iter()
                .find(|p| p.display_name == filter || p.display_name.contains(filter))
                .ok_or_else(|| format!("no matching MIDI port for '{filter}'"))?
        } else {
            let mut ports = ports;
            let pos = ports.iter().position(|p| p.is_gp150).or(if ports.len() == 1 { Some(0) } else { None });
            match pos {
                Some(i) => ports.swap_remove(i),
                None => {
                    return Err(format!(
                        "no GP-150 / OpenGP150 USB-MIDI port detected (connect pedal via USB). Seen ports: {}",
                        if ports.is_empty() { "none".to_string() } else { ports.iter().map(|p| p.display_name.clone()).collect::<Vec<_>>().join(", ") }
                    ));
                }
            }
        };

        let mut midi_in =
            MidiInput::new("opengp150-in").map_err(|e| format!("MIDI input init failed: {e}"))?;
        midi_in.ignore(Ignore::None);
        let midi_out =
            MidiOutput::new("opengp150-out").map_err(|e| format!("MIDI output init failed: {e}"))?;

        let in_port = midi_in
            .ports()
            .get(chosen.in_index)
            .cloned()
            .ok_or_else(|| "selected MIDI input port vanished".to_string())?;
        let out_port = midi_out
            .ports()
            .get(chosen.out_index)
            .cloned()
            .ok_or_else(|| "selected MIDI output port vanished".to_string())?;

        let (tx, rx) = mpsc::channel();
        let mut parser = Parser::default();
        let last_rx_tag = Arc::new(AtomicU8::new(0));
        let last_rx_tag_cb = Arc::clone(&last_rx_tag);
        let trace_midi = std::env::var_os("OPENGP150_TRACE_MIDI").is_some();
        let in_conn = midi_in
            .connect(
                &in_port,
                "opengp150-rx",
                move |_stamp, msg, _| {
                    if trace_midi {
                        eprintln!("[MIDI RX {}B] {:02x?}", msg.len(), msg);
                    }
                    if msg.first() == Some(&0xF0) && msg.last() == Some(&0xF7) {
                        match parser.receive(msg) {
                            Ok(Some(ev)) => {
                                if matches!(ev, RxEvent::Packet(_)) {
                                    last_rx_tag_cb.store(parser.last_packet_tag, Ordering::Relaxed);
                                }
                                let _ = tx.send(Ok(ev));
                            }
                            Ok(None) => {}
                            Err(e) => {
                                let _ = tx.send(Err(e));
                            }
                        }
                    }
                },
                (),
            )
            .map_err(|e| format!("MIDI input connect failed: {e}"))?;

        let out_conn = midi_out
            .connect(&out_port, "opengp150-tx")
            .map_err(|e| format!("MIDI output connect failed: {e}"))?;

        Self::from_transport(
            chosen.display_name,
            LinkTransport::UsbMidi {
                _in_conn: in_conn,
                out_conn,
            },
            rx,
            last_rx_tag,
            session_timeout,
        )
    }

    fn from_transport(
        port_name: String,
        transport: LinkTransport,
        rx: Receiver<Result<RxEvent, String>>,
        last_rx_tag: Arc<AtomicU8>,
        session_timeout: Duration,
    ) -> Result<Self, String> {
        let trace_midi = std::env::var_os("OPENGP150_TRACE_MIDI").is_some();
        let ble = transport.is_ble();
        let mut link = Self {
            port_name,
            session_mode: None,
            transport,
            rx,
            next_tag: 1,
            last_rx_tag,
            pending_scene_syncs: Vec::new(),
        };
        let syn = build_syn_sysex(0x02);
        if trace_midi {
            eprintln!("[MIDI TX SYN {}B] {:02x?}", syn.len(), syn);
        }
        let _ = link.transport.send(&syn);
        let start = Instant::now();
        let mut retried = false;
        let wait_window = if ble {
            Duration::from_millis(1200)
        } else {
            Duration::from_millis(600)
        };
        let retry_at = if ble {
            Duration::from_millis(500)
        } else {
            Duration::from_millis(250)
        };
        while start.elapsed() < wait_window {
            if !retried && start.elapsed() >= retry_at {
                if trace_midi {
                    eprintln!("[MIDI TX SYN {}B] {:02x?}", syn.len(), syn);
                }
                let _ = link.transport.send(&syn);
                retried = true;
            }
            match link.rx.recv_timeout(Duration::from_millis(40)) {
                Ok(Ok(RxEvent::Control(ControlFrame::SynAck { .. }))) => {
                    std::thread::sleep(Duration::from_millis(15));
                    while let Ok(ev) = link.rx.try_recv() {
                        if matches!(ev, Ok(RxEvent::Control(ControlFrame::Syn { .. }))) {
                            send_syn_ack(&mut link.transport, trace_midi);
                        }
                    }
                    break;
                }
                Ok(Ok(RxEvent::Control(ControlFrame::Syn { .. }))) => {
                    send_syn_ack(&mut link.transport, trace_midi);
                    std::thread::sleep(Duration::from_millis(30));
                    while let Ok(ev) = link.rx.try_recv() {
                        if matches!(ev, Ok(RxEvent::Control(ControlFrame::Syn { .. }))) {
                            send_syn_ack(&mut link.transport, trace_midi);
                        }
                    }
                    break;
                }
                Ok(Ok(_)) => continue,
                Ok(Err(_)) | Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        if let Ok(Some(pkt)) = link.command_with_timeout(3, CMD_SESSION_OPEN, &[], true, false, session_timeout) {
            link.session_mode = pkt.body.get(4).copied();
        }
        Ok(link)
    }

    pub fn command(
        &mut self,
        sub: u8,
        cmd: u32,
        payload: &[u8],
        expect_reply: bool,
    ) -> Result<Option<Packet>, String> {
        let timeout = if self.is_ble() {
            Duration::from_millis(8000)
        } else {
            Duration::from_millis(2000)
        };
        self.command_with_timeout(sub, cmd, payload, expect_reply, false, timeout)
    }

    pub fn command_with_timeout(
        &mut self,
        sub: u8,
        cmd: u32,
        payload: &[u8],
        expect_reply: bool,
        wait_ack: bool,
        timeout: Duration,
    ) -> Result<Option<Packet>, String> {
        self.command_with_timeout_progress(
            sub,
            cmd,
            payload,
            expect_reply,
            wait_ack,
            timeout,
            |_, _, _| {},
        )
    }

    fn record_if_scene_sync(&mut self, pkt: &Packet) -> bool {
        if pkt.cmd == CMD_CUSTOM_SCENE_SYNC {
            if let Some(ev) = SceneSyncEvent::decode(&pkt.body) {
                self.pending_scene_syncs.push(ev);
            }
            return true;
        }
        false
    }

    fn drain_rx_preserving_pushes(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            if let Ok(RxEvent::Packet(pkt)) = ev {
                let _ = self.record_if_scene_sync(&pkt);
            }
        }
    }

    pub fn drain_scene_sync_events(&mut self) -> Vec<SceneSyncEvent> {
        self.drain_rx_preserving_pushes();
        std::mem::take(&mut self.pending_scene_syncs)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn command_with_timeout_progress(
        &mut self,
        sub: u8,
        cmd: u32,
        payload: &[u8],
        expect_reply: bool,
        wait_ack: bool,
        timeout: Duration,
        mut on_tx_progress: impl FnMut(usize, usize, bool),
    ) -> Result<Option<Packet>, String> {
        self.drain_rx_preserving_pushes();
        let tag = self.next_tag;
        self.next_tag = (self.next_tag % 127) + 1;

        let raw_frames = frames(sub, cmd, payload, tag, FRAME_SIZE_DEFAULT)?;
        let trace_midi = std::env::var_os("OPENGP150_TRACE_MIDI").is_some();

        if !expect_reply && !wait_ack {
            let total = raw_frames.len();
            for (idx, f) in raw_frames.iter().enumerate() {
                let sysex = to_sysex(f)?;
                self.transport.send_nonblocking(&sysex)?;
                on_tx_progress(idx + 1, total, false);
            }
            on_tx_progress(total, total, true);
            return Ok(None);
        }

        let ble = self.is_ble();
        send_sysex_frames_with_progress(
            &mut self.transport,
            &raw_frames,
            0,
            cmd,
            "PKT",
            trace_midi,
            |sent, total| on_tx_progress(sent, total, false),
        )?;
        on_tx_progress(raw_frames.len(), raw_frames.len(), false);

        let start = Instant::now();
        let deadline = start + timeout;
        let retry_interval = if ble && raw_frames.len() > 4 {
            Duration::from_millis(15_000)
        } else {
            Duration::from_millis(1200)
        };
        let mut got_ack = false;
        let mut next_retry_at = start + retry_interval;
        let mut retries_left = if ble && raw_frames.len() > 4 { 1u8 } else { 2u8 };
        while Instant::now() < deadline {
            if crate::ble::is_shutting_down() {
                return Err("transport shutting down".to_string());
            }
            if !got_ack && retries_left > 0 && Instant::now() >= next_retry_at {
                retries_left -= 1;
                next_retry_at = Instant::now() + retry_interval;
                send_sysex_frames(&mut self.transport, &raw_frames, 0, cmd, "RETRY", trace_midi)?;
            }
            let remain = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(remain.min(Duration::from_millis(50))) {
                Ok(Ok(RxEvent::Packet(pkt))) => {
                    if cmd != CMD_CUSTOM_SCENE_SYNC && self.record_if_scene_sync(&pkt) {
                        continue;
                    }
                    let rx_tag = self.last_rx_tag.load(Ordering::Relaxed);
                    let ack = ack_sysex(rx_tag);
                    if trace_midi {
                        eprintln!(
                            "[MIDI RX PKT sub={} cmd=0x{:05x} {}B] {:02x?}",
                            pkt.sub,
                            pkt.cmd,
                            pkt.body.len(),
                            &pkt.body[..pkt.body.len().min(32)]
                        );
                        eprintln!("[MIDI TX ACK {}B] {:02x?}", ack.len(), ack);
                    }
                    let _ = self.transport.send_nonblocking(&ack);
                    if !self.is_ble() {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    if (expect_reply && pkt.cmd == cmd)
                        || (!expect_reply && wait_ack && pkt.cmd == cmd)
                    {
                        if trace_midi {
                            eprintln!(
                                "[MIDI CMD 0x{cmd:05x} reply in {}ms sub={} body_len={}]",
                                start.elapsed().as_millis(),
                                pkt.sub,
                                pkt.body.len()
                            );
                        }
                        on_tx_progress(raw_frames.len(), raw_frames.len(), true);
                        return Ok(Some(pkt));
                    }
                }
                Ok(Ok(RxEvent::Ack { tag: ack_tag, ok })) => {
                    if trace_midi {
                        eprintln!("[MIDI RX ACK tag={} ok={}]", ack_tag, ok);
                    }
                    if ack_tag == tag {
                        if !ok {
                            return Err(format!("device rejected command 0x{cmd:05x} (NACK)"));
                        }
                        got_ack = true;
                        if !expect_reply {
                            on_tx_progress(raw_frames.len(), raw_frames.len(), true);
                            return Ok(None);
                        }
                    }
                }
                Ok(Ok(RxEvent::Control(ctrl))) => {
                    if trace_midi {
                        eprintln!("[MIDI RX CTRL {:?}]", ctrl);
                    }
                    match ctrl {
                        ControlFrame::Syn { .. } => {
                            send_syn_ack(&mut self.transport, trace_midi);
                        }
                        ControlFrame::SynAck { .. } => {}
                        ControlFrame::Window { msg_id, start_seq, .. } => {
                            if msg_id == 0 || msg_id == tag {
                                send_sysex_frames(
                                    &mut self.transport,
                                    &raw_frames,
                                    start_seq as usize,
                                    cmd,
                                    "WIN",
                                    trace_midi,
                                )?;
                            }
                        }
                        ControlFrame::ResendReq { msg_id, .. } => {
                            if msg_id == 0 || msg_id == tag {
                                send_sysex_frames(
                                    &mut self.transport,
                                    &raw_frames,
                                    0,
                                    cmd,
                                    "RESEND",
                                    trace_midi,
                                )?;
                            }
                        }
                        _ => {}
                    }
                }
                Ok(Err(e)) => {
                    if self.is_ble() {
                        if trace_midi {
                            eprintln!("[MIDI BLE RX ERR] {e}");
                        }
                        continue;
                    }
                    return Err(format!("SysEx receive error: {e}"));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("MIDI receive channel disconnected".to_string());
                }
            }
        }
        Err(format!("timed out waiting for GP-150 reply to 0x{cmd:05x}"))
    }

    pub fn send_raw_midi(&mut self, msg: &[u8]) -> Result<(), String> {
        self.transport.send(msg)
    }

    pub fn send_bulk_fire_and_forget(&mut self, payload: &[u8]) -> Result<(), String> {
        let tag = self.next_tag;
        self.next_tag = (self.next_tag % 127) + 1;
        let raw_frames = frames(3, CMD_CUSTOM_BULK_XFER, payload, tag, FRAME_SIZE_DEFAULT)?;
        send_sysex_frames(&mut self.transport, &raw_frames, 0, CMD_CUSTOM_BULK_XFER, "BULK", false)
    }

    pub fn wait_bulk_status_update(&mut self, timeout: Duration) -> Result<Option<BulkStatus>, String> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let remain = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(remain.min(Duration::from_millis(60))) {
                Ok(Ok(RxEvent::Packet(pkt))) => {
                    if self.record_if_scene_sync(&pkt) {
                        continue;
                    }
                    let rx_tag = self.last_rx_tag.load(Ordering::Relaxed);
                    let _ = self.transport.send_nonblocking(&ack_sysex(rx_tag));
                    if pkt.cmd == CMD_CUSTOM_BULK_XFER
                        && let Some(st) = BulkStatus::decode(&pkt.body)
                    {
                        return Ok(Some(st));
                    }
                }
                Ok(Ok(_)) => continue,
                Ok(Err(e)) => {
                    if self.is_ble() {
                        continue;
                    }
                    return Err(format!("SysEx receive error: {e}"));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => return Ok(None),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("MIDI link disconnected".to_string());
                }
            }
        }
        Ok(None)
    }

    pub fn send_htfw_frame(&mut self, sysex: &[u8]) -> Result<(), String> {
        let trace_midi = std::env::var_os("OPENGP150_TRACE_MIDI").is_some();
        let mut last_err = "timed out waiting for HTFW ACK".to_string();
        for attempt in 0..=HTFW_MAX_RETRIES {
            self.drain_rx_preserving_pushes();
            if trace_midi {
                eprintln!("[MIDI TX HTFW {}B attempt={}] {:02x?}", sysex.len(), attempt, sysex);
            }
            self.transport.send(sysex)?;
            let deadline = Instant::now() + Duration::from_millis(3000);
            let mut retry_needed = false;
            while Instant::now() < deadline {
                let remain = deadline.saturating_duration_since(Instant::now());
                match self.rx.recv_timeout(remain.min(Duration::from_millis(100))) {
                    Ok(Ok(RxEvent::Ack { ok, .. })) => {
                        if ok {
                            return Ok(());
                        }
                        last_err = "device returned HTFW NACK".to_string();
                        retry_needed = true;
                        break;
                    }
                    Ok(Ok(_)) => continue,
                    Ok(Err(e)) => return Err(format!("HTFW ACK parse error: {e}")),
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        return Err("MIDI channel disconnected during HTFW transfer".to_string());
                    }
                }
            }
            if !retry_needed {
                last_err = "timed out waiting for HTFW ACK".to_string();
            }
            if attempt == HTFW_MAX_RETRIES {
                return Err(format!("{last_err} after {} retries", HTFW_MAX_RETRIES));
            }
        }
        Err(last_err)
    }
}

/// Live local instance of the clean-room `OpenGP150-FW` engine communicated with over real SysEx frames.
pub struct VirtualFirmware {
    pub node: Box<FwNode>,
    rx: Box<FwSysExReceiver>,
    host_parser: Parser,
    next_tag: u8,
    pending_scene_syncs: Vec<SceneSyncEvent>,
}

/// Allocates and initializes a [`FwNode`] directly on the heap without staging ~600 KiB on the stack.
pub fn box_fw_node() -> Box<FwNode> {
    const INIT: FwNode = FwNode::new();
    let mut node = unsafe {
        let layout = std::alloc::Layout::new::<FwNode>();
        let ptr = std::alloc::alloc(layout) as *mut FwNode;
        if ptr.is_null() {
            std::alloc::handle_alloc_error(layout);
        }
        std::ptr::copy_nonoverlapping(&INIT, ptr, 1);
        Box::from_raw(ptr)
    };
    node.init_defaults();
    node
}

impl Default for VirtualFirmware {
    fn default() -> Self {
        Self {
            node: box_fw_node(),
            rx: Box::default(),
            host_parser: Parser::default(),
            next_tag: 1,
            pending_scene_syncs: Vec::new(),
        }
    }
}

impl VirtualFirmware {
    pub fn command(
        &mut self,
        sub: u8,
        cmd: u32,
        payload: &[u8],
        expect_reply: bool,
    ) -> Result<Option<Packet>, String> {
        let tag = self.next_tag;
        self.next_tag = (self.next_tag % 127) + 1;

        let raw_frames = frames(sub, cmd, payload, tag, FRAME_SIZE_DEFAULT)?;
        let mut responses = Vec::new();
        for f in &raw_frames {
            let syx = to_sysex(f)?;
            self.rx
                .process_sysex(&mut self.node, &syx, |reply_syx| {
                    responses.push(reply_syx.to_vec());
                })
                .map_err(|e| format!("Virtual OpenGP150-FW SysEx error: {e}"))?;
        }

        let mut reply_pkt = None;
        for rep in responses {
            if let Some(ev) = self.host_parser.receive(&rep)? {
                match ev {
                    RxEvent::Packet(p) => reply_pkt = Some(p),
                    RxEvent::Ack { ok: false, .. } => {
                        return Err(format!("OpenGP150-FW rejected command 0x{cmd:05x}"));
                    }
                    RxEvent::Ack { ok: true, .. } | RxEvent::Control(_) => {}
                }
            }
        }
        if let Some(ev) = self.node.take_pending_scene_sync() {
            self.pending_scene_syncs.push(ev);
        }
        if expect_reply && reply_pkt.is_none() {
            return Err(format!("missing OpenGP150-FW reply for 0x{cmd:05x}"));
        }
        Ok(reply_pkt)
    }

    pub fn send_raw_midi(&mut self, msg: &[u8]) -> Result<(), String> {
        let mut p = opengp150_core::midi::MidiByteParser::new();
        for &b in msg {
            if let Some(m) = p.feed_byte(b) {
                let _ = self.node.process_midi_message(
                    opengp150_core::midi::MidiTransport::Usb,
                    m,
                    0,
                );
            }
        }
        if let Some(ev) = self.node.take_pending_scene_sync() {
            self.pending_scene_syncs.push(ev);
        }
        Ok(())
    }

    pub fn drain_scene_sync_events(&mut self) -> Vec<SceneSyncEvent> {
        if let Some(ev) = self.node.take_pending_scene_sync() {
            self.pending_scene_syncs.push(ev);
        }
        std::mem::take(&mut self.pending_scene_syncs)
    }

    pub fn send_htfw_frame(&mut self, sysex: &[u8]) -> Result<(), String> {
        let mut ack_ok = None;
        self.rx
            .process_sysex(&mut self.node, sysex, |rep| {
                if let Some(ok) = parse_ht_midi_ack(rep) {
                    ack_ok = Some(ok);
                }
            })
            .map_err(|e| format!("Virtual OpenGP150-FW HTFW error: {e}"))?;
        match ack_ok {
            Some(true) => Ok(()),
            Some(false) => Err("Virtual OpenGP150-FW rejected HTFW packet".to_string()),
            None => Err("missing Virtual OpenGP150-FW HTFW ACK".to_string()),
        }
    }
}

/// Unified controller transport over either physical USB-MIDI or OpenGP150-FW Virtual DSP.
pub enum TargetLink {
    Hardware(Link),
    Virtual(VirtualFirmware),
}

impl TargetLink {
    pub fn label(&self) -> &str {
        match self {
            Self::Hardware(l) => &l.port_name,
            Self::Virtual(_) => "OpenGP150-FW Virtual Engine",
        }
    }

    pub fn is_virtual(&self) -> bool {
        matches!(self, Self::Virtual(_))
    }

    pub fn is_ble(&self) -> bool {
        matches!(self, Self::Hardware(l) if l.is_ble())
    }

    pub fn session_mode(&self) -> Option<u8> {
        match self {
            Self::Hardware(l) => l.session_mode,
            Self::Virtual(_) => Some(1),
        }
    }

    pub fn drain_scene_sync_events(&mut self) -> Vec<SceneSyncEvent> {
        match self {
            Self::Hardware(l) => l.drain_scene_sync_events(),
            Self::Virtual(v) => v.drain_scene_sync_events(),
        }
    }

    pub fn command(
        &mut self,
        sub: u8,
        cmd: u32,
        payload: &[u8],
        expect_reply: bool,
    ) -> Result<Option<Packet>, String> {
        match self {
            Self::Hardware(l) => l.command(sub, cmd, payload, expect_reply),
            Self::Virtual(v) => v.command(sub, cmd, payload, expect_reply),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn command_with_timeout(
        &mut self,
        sub: u8,
        cmd: u32,
        payload: &[u8],
        expect_reply: bool,
        wait_ack: bool,
        timeout: Duration,
    ) -> Result<Option<Packet>, String> {
        self.command_with_timeout_progress(
            sub,
            cmd,
            payload,
            expect_reply,
            wait_ack,
            timeout,
            |_, _, _| {},
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn command_with_timeout_progress(
        &mut self,
        sub: u8,
        cmd: u32,
        payload: &[u8],
        expect_reply: bool,
        wait_ack: bool,
        timeout: Duration,
        mut on_tx_progress: impl FnMut(usize, usize, bool),
    ) -> Result<Option<Packet>, String> {
        match self {
            Self::Hardware(l) => l.command_with_timeout_progress(
                sub,
                cmd,
                payload,
                expect_reply,
                wait_ack,
                timeout,
                on_tx_progress,
            ),
            Self::Virtual(v) => {
                on_tx_progress(1, 2, false);
                let res = v.command(sub, cmd, payload, expect_reply)?;
                on_tx_progress(2, 2, true);
                Ok(res)
            }
        }
    }

    pub fn read_preset(&mut self, slot: Option<u16>) -> Result<Preset, String> {
        let req = build_preset_read(slot);
        let pkt = self
            .command(3, CMD_PRESET_READ, &req, true)?
            .ok_or_else(|| "missing preset reply packet".to_string())?;
        Preset::parse(&pkt.body)
    }

    pub fn save_preset(&mut self, slot: u16, name: &str) -> Result<(), String> {
        let req = build_preset_save(slot, name)?;
        self.command(0, CMD_PRESET_SAVE, &req, false)?;
        Ok(())
    }

    pub fn rename_preset(&mut self, slot: u16, name: &str) -> Result<(), String> {
        let req = build_preset_rename(slot, name)?;
        self.command(0, CMD_PRESET_RENAME, &req, false)?;
        Ok(())
    }

    pub fn set_fx_power(&mut self, slot_idx: u8, enabled: bool) -> Result<(), String> {
        let req = build_fx_power(slot_idx, enabled);
        self.command(0, CMD_FX_POWER, &req, false)?;
        Ok(())
    }

    pub fn select_fx(&mut self, slot_idx: u8, effect_id: u32) -> Result<(), String> {
        let req = build_fx_select(slot_idx, effect_id);
        self.command(0, CMD_FX_SELECT, &req, false)?;
        Ok(())
    }

    pub fn set_fx_param(
        &mut self,
        slot_idx: u8,
        effect_id: u32,
        param_idx: u8,
        value: f32,
    ) -> Result<(), String> {
        let req = build_fx_param(slot_idx, effect_id, param_idx, value);
        self.command(0, CMD_FX_PARAM, &req, false)?;
        Ok(())
    }

    pub fn set_chain_order(&mut self, order: &[u8; 12]) -> Result<(), String> {
        let req = build_chain_order(order)?;
        self.command(0, CMD_CHAIN_ORDER, &req, false)?;
        Ok(())
    }

    pub fn set_slot_routes(&mut self, routes: &[u8; 12]) -> Result<[u8; 12], String> {
        let req = encode_custom_write::<12>(|b| {
            for i in 0..12 {
                b[i] = routes[i].min(2);
            }
        });
        self.custom_exchange(CMD_CUSTOM_SLOT_ROUTES, &req, |b| b.try_into().ok())
    }

    pub fn read_library_slots(&mut self, kind: LibraryKind) -> Result<Vec<SlotEntry>, String> {
        let req = build_slots_read(kind);
        let pkt = self
            .command(3, kind.read_cmd(), &req, true)?
            .ok_or_else(|| "missing library slot reply".to_string())?;
        parse_slot_entries(&pkt.body)
    }

    pub fn upload_library_slot(
        &mut self,
        kind: LibraryKind,
        slot: u16,
        name: &str,
        payload: &[u8],
    ) -> Result<(), String> {
        self.upload_library_slot_with_progress(kind, slot, name, payload, |_, _| {})
    }

    pub fn upload_library_slot_with_progress(
        &mut self,
        kind: LibraryKind,
        slot: u16,
        name: &str,
        payload: &[u8],
        mut on_progress: impl FnMut(f32, &str),
    ) -> Result<(), String> {
        let req = create_import_record(kind, slot, name, payload)?;
        let via = if self.is_ble() {
            "BLE"
        } else if self.is_virtual() {
            "Virtual"
        } else {
            "USB"
        };
        let label = kind.label();
        on_progress(0.03, &format!("Preparing {label} '{name}' for {via} upload..."));

        // Use windowed ACKed bulk transfer on BLE (or when supported) to prevent silent packet drops & 92% hangs.
        if self.is_ble() {
            let bulk_target = match kind {
                LibraryKind::CabIr => Some(BulkTarget::CabIr),
                LibraryKind::Nam => Some(BulkTarget::Nam),
                LibraryKind::Alt => None,
            };
            if let Some(bt_target) = bulk_target {
                match self.bulk_transfer_with_progress(bt_target, slot, &req, &mut on_progress) {
                    Ok(_) => {
                        on_progress(1.0, &format!("Uploaded {label} '{name}' to slot #{}.", slot + 1));
                        return Ok(());
                    }
                    Err(e) if e.contains("timed out waiting for GP-150 reply to 0x330e6") => {
                        on_progress(0.05, "Legacy firmware detected — falling back to SysEx upload...");
                    }
                    Err(e) => return Err(e),
                }
            }
        }

        let timeout = if self.is_ble() {
            Duration::from_millis(60_000)
        } else {
            Duration::from_millis(5000)
        };
        self.command_with_timeout_progress(
            1,
            kind.upload_cmd(),
            &req,
            false,
            true,
            timeout,
            |sent, total, done| {
                if done {
                    on_progress(0.95, &format!("Committing {label} to slot #{}...", slot + 1));
                } else {
                    let frac = (sent as f32 / total.max(1) as f32).clamp(0.0, 1.0);
                    let pct = 0.05 + 0.85 * frac;
                    if sent >= total {
                        on_progress(
                            0.90,
                            &format!("Sent {total}/{total} {via} frames — waiting for pedal ACK..."),
                        );
                    } else {
                        on_progress(
                            pct,
                            &format!("Uploading {label} via {via} ({sent}/{total} frames)..."),
                        );
                    }
                }
            },
        )?;
        on_progress(1.0, &format!("Uploaded {label} '{name}' to slot #{}.", slot + 1));
        Ok(())
    }

    fn bulk_cmd_reply(&mut self, payload: &[u8], timeout: Duration) -> Result<BulkStatus, String> {
        let pkt = match self {
            Self::Hardware(l) => {
                l.command_with_timeout(3, CMD_CUSTOM_BULK_XFER, payload, true, false, timeout)?
            }
            Self::Virtual(v) => v.command(3, CMD_CUSTOM_BULK_XFER, payload, true)?,
        }
        .ok_or_else(|| "missing GP-150 bulk transfer reply".to_string())?;
        BulkStatus::decode(&pkt.body)
            .ok_or_else(|| "malformed GP-150 BulkStatus reply".to_string())
    }

    /// Windowed, offset-ACKed, resumable bulk transfer over BLE or USB with yielded flash-commit keepalives.
    pub fn bulk_transfer_with_progress(
        &mut self,
        target: BulkTarget,
        slot: u16,
        data: &[u8],
        on_progress: &mut impl FnMut(f32, &str),
    ) -> Result<BulkStatus, String> {
        let crc32 = crc32_ieee(data);
        let mut start_req = [0u8; 12];
        start_req[0] = BULK_OP_START;
        start_req[1] = target as u8;
        start_req[2..4].copy_from_slice(&slot.to_le_bytes());
        start_req[4..8].copy_from_slice(&(data.len() as u32).to_le_bytes());
        start_req[8..12].copy_from_slice(&crc32.to_le_bytes());

        let mut st = self.bulk_cmd_reply(&start_req, Duration::from_millis(3000))?;
        if st.state == BulkState::Error {
            return Err(st.error.message().to_string());
        }

        let is_ble = self.is_ble();
        let via = if is_ble {
            "BLE"
        } else if self.is_virtual() {
            "Virtual"
        } else {
            "USB"
        };
        let max_retries: usize = if is_ble { 12 } else { 5 };
        let mut chunk_size: usize = if is_ble { 80 } else { 96 };
        let mut window_chunks: usize = if is_ble { 2 } else { 4 };

        let mut offset = (st.confirmed_offset as usize).min(data.len());
        if offset > 0 {
            on_progress(
                0.05 + 0.85 * (offset as f32 / data.len().max(1) as f32),
                &format!("Resuming {via} transfer at {offset}/{} B...", data.len()),
            );
        }

        let mut window_retries = 0usize;
        while offset < data.len() {
            let win_start = offset;
            let mut cursor = win_start;
            let mut sent_in_win = 0usize;
            let mut last_chunk_payload = Vec::with_capacity(6 + chunk_size);
            while cursor < data.len() && sent_in_win < window_chunks {
                let end = (cursor + chunk_size).min(data.len());
                let is_win_end = end == data.len() || sent_in_win + 1 == window_chunks;
                last_chunk_payload.clear();
                last_chunk_payload.push(BULK_OP_CHUNK);
                last_chunk_payload.push(u8::from(is_win_end));
                last_chunk_payload.extend_from_slice(&(cursor as u32).to_le_bytes());
                last_chunk_payload.extend_from_slice(&data[cursor..end]);
                if is_win_end {
                    st = match self.bulk_cmd_reply(&last_chunk_payload, Duration::from_millis(2500)) {
                        Ok(s) => s,
                        Err(_) => {
                            // Poll authoritative confirmed_offset on missed window ACK
                            match self.bulk_cmd_reply(&[BULK_OP_STATUS], Duration::from_millis(1500)) {
                                Ok(s) => s,
                                Err(e) => {
                                    window_retries += 1;
                                    if is_ble {
                                        chunk_size = 64;
                                        window_chunks = 1;
                                    }
                                    if window_retries > max_retries {
                                        return Err(format!(
                                            "{via} link interrupted at {offset}/{} B ({e}) — tap Retry to resume",
                                            data.len()
                                        ));
                                    }
                                    let backoff_ms = (80u64 << window_retries.saturating_sub(1).min(2)).min(320);
                                    std::thread::sleep(Duration::from_millis(backoff_ms));
                                    continue;
                                }
                            }
                        }
                    };
                } else {
                    match self {
                        Self::Hardware(l) => l.send_bulk_fire_and_forget(&last_chunk_payload)?,
                        Self::Virtual(v) => {
                            let _ = v.command(3, CMD_CUSTOM_BULK_XFER, &last_chunk_payload, false)?;
                        }
                    }
                }
                cursor = end;
                sent_in_win += 1;
            }

            if st.state == BulkState::Error {
                let _ = self.bulk_cmd_reply(&[BULK_OP_ABORT], Duration::from_millis(800));
                return Err(st.error.message().to_string());
            }
            let confirmed = (st.confirmed_offset as usize).min(data.len());
            if confirmed > win_start {
                offset = confirmed;
                window_retries = 0;
                let frac = offset as f32 / data.len().max(1) as f32;
                on_progress(
                    0.05 + 0.85 * frac,
                    &format!("Uploading via {via} ({}/{} KB)...", offset / 1024, data.len() / 1024),
                );
            } else {
                offset = confirmed;
                window_retries += 1;
                if is_ble {
                    chunk_size = 64;
                    window_chunks = 1;
                }
                if window_retries > max_retries {
                    return Err(format!(
                        "{via} chunk loss at {offset}/{} B after {max_retries} retries — tap Retry to resume",
                        data.len()
                    ));
                }
                let backoff_ms = (80u64 << window_retries.saturating_sub(1).min(2)).min(320);
                std::thread::sleep(Duration::from_millis(backoff_ms));
            }
        }

        on_progress(0.91, "Verifying staged CRC-32 & committing to flash...");
        st = self.bulk_cmd_reply(&[BULK_OP_COMMIT], Duration::from_millis(4000))?;
        if st.state == BulkState::Error {
            return Err(st.error.message().to_string());
        }
        if matches!(st.state, BulkState::Done | BulkState::ReadyToReboot) {
            on_progress(1.0, "Committed & verified in flash.");
            return Ok(st);
        }

        // Yielded sector-by-sector flash commit watchdog: resets 30 s timer on every progress packet,
        // and polls GET_TRANSFER_STATUS every 1.5 s if a BLE notification was dropped.
        let mut last_progress = Instant::now();
        let mut last_poll = Instant::now();
        while last_progress.elapsed() < Duration::from_secs(30) {
            let pct = (st.progress_pct as f32 / 100.0).clamp(0.92, 0.99);
            on_progress(pct, &format!("Committing to flash ({}%)...", st.progress_pct));

            let next_st = match self {
                Self::Hardware(l) => l.wait_bulk_status_update(Duration::from_millis(500))?,
                Self::Virtual(_) => None,
            };
            if let Some(upd) = next_st {
                st = upd;
                last_progress = Instant::now();
            } else if last_poll.elapsed() >= Duration::from_millis(1500) {
                last_poll = Instant::now();
                if let Ok(polled) = self.bulk_cmd_reply(&[BULK_OP_STATUS], Duration::from_millis(1500)) {
                    st = polled;
                    last_progress = Instant::now();
                }
            }
            if st.state == BulkState::Error {
                return Err(st.error.message().to_string());
            }
            if matches!(st.state, BulkState::Done | BulkState::ReadyToReboot) {
                on_progress(1.0, "Committed & verified in flash.");
                return Ok(st);
            }
        }
        Err(BulkError::FlashWriteFailed.message().to_string())
    }

    pub fn custom_info(&mut self) -> Result<CustomFwInfo, String> {
        let pkt = self
            .command(3, CMD_CUSTOM_INFO, &[], true)?
            .ok_or_else(|| "missing custom FW info reply".to_string())?;
        CustomFwInfo::decode(&pkt.body)
            .ok_or_else(|| "invalid CustomFwInfo reply (target may run stock firmware)".to_string())
    }

    pub fn custom_telemetry(&mut self) -> Result<CustomTelemetry, String> {
        self.custom_telemetry_with_gr(None)
    }

    /// Queries live telemetry while optionally enabling edit-screen Dynamics Gain Reduction
    /// metering on `gr_slot` (`None` disables host GR metering for zero idle DSP overhead).
    pub fn custom_telemetry_with_gr(&mut self, gr_slot: Option<usize>) -> Result<CustomTelemetry, String> {
        let req = match gr_slot {
            Some(s) if s < opengp150_core::BLOCK_COUNT => [1u8, s as u8],
            _ => [1u8, 0xFFu8],
        };
        let pkt = self
            .command(3, CMD_CUSTOM_TELEMETRY, &req, true)?
            .ok_or_else(|| "missing custom telemetry reply".to_string())?;
        CustomTelemetry::decode(&pkt.body)
            .ok_or_else(|| "invalid CustomTelemetry reply".to_string())
    }

    /// Single-shot bounded-timeout telemetry poll so USB-C unplug never blocks the UI thread.
    pub fn custom_telemetry_with_gr_timeout(
        &mut self,
        gr_slot: Option<usize>,
        timeout: Duration,
    ) -> Result<CustomTelemetry, String> {
        let req = match gr_slot {
            Some(s) if s < opengp150_core::BLOCK_COUNT => [1u8, s as u8],
            _ => [1u8, 0xFFu8],
        };
        let pkt = self
            .command_with_timeout(3, CMD_CUSTOM_TELEMETRY, &req, true, false, timeout)?
            .ok_or_else(|| "missing custom telemetry reply".to_string())?;
        CustomTelemetry::decode(&pkt.body)
            .ok_or_else(|| "invalid CustomTelemetry reply".to_string())
    }

    /// Fetches up to `16` preset slot names starting at `start_slot` (1-based) in a single batched frame.
    pub fn read_preset_names_batch(
        &mut self,
        start_slot: u16,
        count: u8,
    ) -> Result<Vec<(u16, String)>, String> {
        let s = opengp150_core::normalize_preset_slot(start_slot) as u8;
        let c = count.clamp(1, 16);
        let pkt = self
            .command(3, CMD_CUSTOM_PRESET_NAMES, &[s, c], true)?
            .ok_or_else(|| "missing preset names batch reply".to_string())?;
        if pkt.body.len() < 4 {
            return Err("invalid preset names batch reply".to_string());
        }
        let first = pkt.body[0] as u16;
        let n = pkt.body[1] as usize;
        if pkt.body.len() < 4 + n * 16 {
            return Err("truncated preset names batch reply".to_string());
        }
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let off = 4 + i * 16;
            let raw = opengp150_core::decode_cstr(&pkt.body[off..off + 16])
                .trim()
                .to_string();
            let slot_id = first + i as u16;
            let name = if raw.is_empty() {
                format!("Preset {slot_id:03}")
            } else {
                raw
            };
            out.push((slot_id, name));
        }
        Ok(out)
    }

    pub fn flash_diag(&mut self) -> Result<[u8; 16], String> {
        let pkt = self
            .command(3, CMD_CUSTOM_FL_INSPECT, &[], true)?
            .ok_or_else(|| "missing flash diagnostic reply".to_string())?;
        pkt.body
            .as_slice()
            .try_into()
            .map_err(|_| format!("invalid flash diag length: {} bytes", pkt.body.len()))
    }

    pub fn boot_diag(&mut self) -> Result<[u8; 16], String> {
        let pkt = self
            .command(3, CMD_CUSTOM_FL_INSPECT, &[1], true)?
            .ok_or_else(|| "missing boot diagnostic reply".to_string())?;
        pkt.body
            .as_slice()
            .try_into()
            .map_err(|_| format!("invalid boot diag length: {} bytes", pkt.body.len()))
    }

    pub fn fault_diag(&mut self) -> Result<Option<opengp150_core::FaultDumpRecord>, String> {
        let pkt = self
            .command(3, CMD_CUSTOM_FL_INSPECT, &[2], true)?
            .ok_or_else(|| "missing fault diagnostic reply".to_string())?;
        if pkt.body.iter().all(|&b| b == 0) {
            return Ok(None);
        }
        Ok(opengp150_core::FaultDumpRecord::decode(&pkt.body))
    }

    pub fn clear_fault_diag(&mut self) -> Result<(), String> {
        let _ = self
            .command(3, CMD_CUSTOM_FL_INSPECT, &[3], true)?
            .ok_or_else(|| "missing clear-fault reply".to_string())?;
        Ok(())
    }

    pub fn reboot_app(&mut self) -> Result<(), String> {
        let _ = self
            .command(3, CMD_CUSTOM_FL_INSPECT, &[4], true)?
            .ok_or_else(|| "missing reboot reply".to_string())?;
        Ok(())
    }

    pub fn audio_hw_diag(&mut self) -> Result<[u8; 32], String> {
        let pkt = self
            .command(3, CMD_CUSTOM_AUDIO_DIAG, &[], true)?
            .ok_or_else(|| "missing audio HW diagnostic reply".to_string())?;
        pkt.body
            .as_slice()
            .try_into()
            .map_err(|_| format!("invalid audio HW diag length: {} bytes", pkt.body.len()))
    }

    pub fn bt_diag(&mut self) -> Result<[u8; 32], String> {
        let pkt = self
            .command(3, CMD_CUSTOM_BT_DIAG, &[], true)?
            .ok_or_else(|| "missing BT diagnostic reply".to_string())?;
        pkt.body
            .as_slice()
            .try_into()
            .map_err(|_| format!("invalid BT diag length: {} bytes", pkt.body.len()))
    }

    pub fn set_bt_enabled(&mut self, enabled: bool) -> Result<[u8; 32], String> {
        let pkt = self
            .command(3, CMD_CUSTOM_BT_DIAG, &[1, u8::from(enabled)], true)?
            .ok_or_else(|| "missing BT toggle reply".to_string())?;
        pkt.body
            .as_slice()
            .try_into()
            .map_err(|_| format!("invalid BT toggle reply length: {} bytes", pkt.body.len()))
    }

    pub fn read_nam_diag(&mut self) -> Result<CustomNamDiag, String> {
        self.custom_exchange(CMD_CUSTOM_NAM_DIAG, &[], CustomNamDiag::decode)
    }

    pub fn read_ext_diag(&mut self) -> Result<CustomExtDiag, String> {
        self.custom_exchange(CMD_CUSTOM_EXT_DIAG, &[], CustomExtDiag::decode)
    }

    /// Reads 48-byte display names + occupied flags for all 10 NAM and 10 Cab IR slots.
    pub fn read_slot_long_names(&mut self) -> Result<(Vec<(bool, String)>, Vec<(bool, String)>), String> {
        let pkt = self
            .command(3, CMD_CUSTOM_SLOT_NAMES, &[0], true)?
            .ok_or_else(|| "missing slot names reply".to_string())?;
        if pkt.body.len() < opengp150_core::SLOT_NAMES_WIRE_LEN {
            return Err(format!("invalid slot names reply length {}", pkt.body.len()));
        }
        let nam_mask = u16::from_le_bytes([pkt.body[0], pkt.body[1]]);
        let cab_mask = u16::from_le_bytes([pkt.body[2], pkt.body[3]]);
        let n_len = opengp150_core::SLOT_LONG_NAME_LEN;
        let mut nam_out = Vec::with_capacity(opengp150_core::NAM_BANK);
        for i in 0..opengp150_core::NAM_BANK {
            let off = 4 + i * n_len;
            let s = opengp150_core::decode_cstr(&pkt.body[off..off + n_len]).trim().to_string();
            nam_out.push(((nam_mask & (1 << i)) != 0, s));
        }
        let mut cab_out = Vec::with_capacity(opengp150_core::CAB_IR_BANK);
        for i in 0..opengp150_core::CAB_IR_BANK {
            let off = 4 + opengp150_core::NAM_BANK * n_len + i * n_len;
            let s = opengp150_core::decode_cstr(&pkt.body[off..off + n_len]).trim().to_string();
            cab_out.push(((cab_mask & (1 << i)) != 0, s));
        }
        Ok((nam_out, cab_out))
    }

    /// Writes a sanitized 48-byte display name for NAM (`kind=0`) or Cab IR (`kind=1`) slot `0..10`.
    pub fn write_slot_long_name(&mut self, kind: u8, slot: u8, name: &str) -> Result<(), String> {
        let mut buf = [0u8; 3 + opengp150_core::SLOT_LONG_NAME_LEN];
        buf[0] = 1;
        buf[1] = kind;
        buf[2] = slot;
        let mut clean = [0u8; opengp150_core::SLOT_LONG_NAME_LEN];
        opengp150_core::sanitize_model_display_name(name.as_bytes(), &mut clean);
        buf[3..].copy_from_slice(&clean);
        let _ = self.command(3, CMD_CUSTOM_SLOT_NAMES, &buf, true)?;
        Ok(())
    }

    pub fn custom_dsp_test(
        &mut self,
        toggle_bypass: Option<bool>,
        blocks: u16,
    ) -> Result<CustomDspTestReport, String> {
        let req = build_custom_dsp_test(toggle_bypass, blocks);
        self.custom_exchange(CMD_CUSTOM_DSP_TEST, &req, CustomDspTestReport::decode)
    }

    fn custom_exchange<T>(
        &mut self,
        cmd: u32,
        req: &[u8],
        decode: fn(&[u8]) -> Option<T>,
    ) -> Result<T, String> {
        let pkt = self
            .command(3, cmd, req, true)?
            .ok_or_else(|| format!("missing reply for 0x{cmd:05x}"))?;
        decode(&pkt.body)
            .ok_or_else(|| format!("invalid reply payload for 0x{cmd:05x} ({} bytes)", pkt.body.len()))
    }

    pub fn get_global(&mut self) -> Result<GlobalSettings, String> {
        self.custom_exchange(CMD_CUSTOM_GLOBAL, &[0], GlobalSettings::decode)
    }

    pub fn set_global(&mut self, g: &GlobalSettings) -> Result<GlobalSettings, String> {
        let req = encode_custom_write::<{ GlobalSettings::WIRE_LEN }>(|b| g.encode(b));
        self.custom_exchange(CMD_CUSTOM_GLOBAL, &req, GlobalSettings::decode)
    }

    pub fn get_custom_lcd_layout(&mut self) -> Result<CustomLcdLayout, String> {
        self.get_custom_lcd_layout_screen(opengp150_core::CUSTOM_LCD_SCREEN_HOME)
    }

    pub fn get_custom_lcd_layout_screen(&mut self, screen_id: u8) -> Result<CustomLcdLayout, String> {
        let sid = screen_id.min((opengp150_core::CUSTOM_LCD_SCREEN_COUNT - 1) as u8);
        self.custom_exchange(CMD_CUSTOM_LCD_LAYOUT, &[0, sid], CustomLcdLayout::decode)
    }

    pub fn set_custom_lcd_layout(
        &mut self,
        layout: &CustomLcdLayout,
    ) -> Result<CustomLcdLayout, String> {
        let mut req = [0u8; 1 + opengp150_core::CUSTOM_LCD_WIRE_LEN];
        req[0] = 1;
        let mut payload = [0u8; opengp150_core::CUSTOM_LCD_WIRE_LEN];
        layout.encode(&mut payload);
        req[1..].copy_from_slice(&payload);
        self.custom_exchange(CMD_CUSTOM_LCD_LAYOUT, &req, CustomLcdLayout::decode)
    }

    pub fn reset_custom_lcd_layout(
        &mut self,
        template_idx: u8,
    ) -> Result<CustomLcdLayout, String> {
        self.reset_custom_lcd_layout_screen(template_idx, opengp150_core::CUSTOM_LCD_SCREEN_HOME)
    }

    pub fn reset_custom_lcd_layout_screen(
        &mut self,
        template_idx: u8,
        screen_id: u8,
    ) -> Result<CustomLcdLayout, String> {
        let tpl = template_idx.min((opengp150_core::CUSTOM_LCD_TEMPLATE_COUNT - 1) as u8);
        let sid = screen_id.min((opengp150_core::CUSTOM_LCD_SCREEN_COUNT - 1) as u8);
        self.custom_exchange(CMD_CUSTOM_LCD_LAYOUT, &[2, tpl, sid], CustomLcdLayout::decode)
    }

    pub fn get_tuner(&mut self) -> Result<TunerState, String> {
        self.custom_exchange(CMD_CUSTOM_TUNER, &[0], TunerState::decode)
    }

    pub fn set_tuner(&mut self, t: &TunerState) -> Result<TunerState, String> {
        let req = encode_custom_write::<{ TunerState::WIRE_LEN }>(|b| t.encode(b));
        self.custom_exchange(CMD_CUSTOM_TUNER, &req, TunerState::decode)
    }

    pub fn get_drum(&mut self) -> Result<DrumState, String> {
        self.custom_exchange(CMD_CUSTOM_DRUM, &[0], DrumState::decode)
    }

    pub fn set_drum(&mut self, d: &DrumState) -> Result<DrumState, String> {
        let req = encode_custom_write::<{ DrumState::WIRE_LEN }>(|b| d.encode(b));
        self.custom_exchange(CMD_CUSTOM_DRUM, &req, DrumState::decode)
    }

    pub fn get_ctrl_map(&mut self) -> Result<PresetControlMap, String> {
        self.custom_exchange(CMD_CUSTOM_CTRL_MAP, &[0], PresetControlMap::decode)
    }

    pub fn set_ctrl_map(&mut self, m: &PresetControlMap) -> Result<PresetControlMap, String> {
        let req = encode_custom_write::<{ PresetControlMap::WIRE_LEN }>(|b| m.encode(b));
        self.custom_exchange(CMD_CUSTOM_CTRL_MAP, &req, PresetControlMap::decode)
    }

    pub fn get_setlist(
        &mut self,
        list_idx: u8,
    ) -> Result<opengp150_core::setlist::Setlist, String> {
        let li = list_idx.min((opengp150_core::SETLIST_COUNT - 1) as u8);
        let mut sl = opengp150_core::setlist::Setlist::empty();
        for chunk in 0..4u8 {
            let start = chunk * 8;
            let pkt = self
                .command(3, opengp150_core::CMD_CUSTOM_SETLIST, &[0x00, li, start, 8], true)?
                .ok_or_else(|| "missing reply for setlist read".to_string())?;
            let b = &pkt.body;
            if b.len() < 22 {
                return Err(format!("short setlist reply ({} bytes)", b.len()));
            }
            if chunk == 0 {
                sl.song_count = b[3].min(opengp150_core::SETLIST_MAX_SONGS as u8);
                sl.name.copy_from_slice(&b[6..22]);
            }
            let actual = (b[5] as usize).min(8).min(opengp150_core::SETLIST_MAX_SONGS - start as usize);
            for i in 0..actual {
                let off = 22 + i * opengp150_core::SongEntry::WIRE_LEN;
                if off + opengp150_core::SongEntry::WIRE_LEN <= b.len() {
                    sl.songs[start as usize + i] = opengp150_core::SongEntry::decode_from(
                        &b[off..off + opengp150_core::SongEntry::WIRE_LEN],
                    );
                }
            }
        }
        Ok(sl)
    }

    pub fn write_setlist(
        &mut self,
        list_idx: u8,
        sl: &opengp150_core::setlist::Setlist,
    ) -> Result<(), String> {
        let li = list_idx.min((opengp150_core::SETLIST_COUNT - 1) as u8);
        let mut meta = [0u8; 20];
        meta[0] = 0x01;
        meta[1] = li;
        meta[2] = 0xFF;
        meta[3] = sl.song_count.min(opengp150_core::SETLIST_MAX_SONGS as u8);
        meta[4..20].copy_from_slice(&sl.name);
        let _ = self.command(3, opengp150_core::CMD_CUSTOM_SETLIST, &meta, true)?;
        let count = meta[3] as usize;
        for si in 0..count {
            let s = &sl.songs[si];
            let mut row = [0u8; 23];
            row[0] = 0x01;
            row[1] = li;
            row[2] = si as u8;
            row[3] = s.preset_idx;
            row[4] = s.default_scene;
            row[5..7].copy_from_slice(&s.bpm_tenths.to_le_bytes());
            row[7..23].copy_from_slice(&s.name);
            let _ = self.command(3, opengp150_core::CMD_CUSTOM_SETLIST, &row, true)?;
        }
        self.save_setlist(li)
    }

    pub fn select_setlist_song(&mut self, list_idx: u8, song_idx: u8) -> Result<(), String> {
        let _ = self.command(3, opengp150_core::CMD_CUSTOM_SETLIST, &[0x02, list_idx, song_idx], true)?;
        Ok(())
    }

    pub fn save_setlist(&mut self, list_idx: u8) -> Result<(), String> {
        let _ = self.command(3, opengp150_core::CMD_CUSTOM_SETLIST, &[0x03, list_idx], true)?;
        Ok(())
    }

    pub fn factory_reset(&mut self, scope: u8) -> Result<(), String> {
        self.command(0, CMD_CUSTOM_FACTORY_RESET, &[scope.min(2)], false)?;
        Ok(())
    }

    pub fn list_user_fx(&mut self) -> Result<Vec<opengp150_core::UserFxSlotSummary>, String> {
        let pkt = self
            .command(3, opengp150_core::CMD_CUSTOM_USER_FX, &[0], true)?
            .ok_or_else(|| "Missing User FX list reply".to_string())?;
        let mut out = Vec::with_capacity(opengp150_core::USER_FX_SLOTS);
        for i in 0..opengp150_core::USER_FX_SLOTS {
            let off = i * opengp150_core::UserFxSlotSummary::WIRE_LEN;
            if let Some(sum) = pkt
                .body
                .get(off..off + opengp150_core::UserFxSlotSummary::WIRE_LEN)
                .and_then(opengp150_core::UserFxSlotSummary::decode)
            {
                out.push(sum);
            } else {
                out.push(opengp150_core::UserFxSlotSummary::empty(i as u8));
            }
        }
        Ok(out)
    }

    pub fn get_user_fx_params(
        &mut self,
        slot: u8,
    ) -> Result<(bool, u8, String, Vec<opengp150_core::UserFxParamDesc>), String> {
        let pkt = self
            .command(3, opengp150_core::CMD_CUSTOM_USER_FX, &[1, slot.min(7)], true)?
            .ok_or_else(|| "Missing User FX params reply".to_string())?;
        if pkt.body.len() < 28 {
            return Err("Truncated User FX params reply".to_string());
        }
        let occ = pkt.body[1] != 0;
        let cat = pkt.body[2];
        let pcnt = (pkt.body[3] as usize).min(opengp150_core::USER_FX_MAX_PARAMS);
        let name_end = pkt.body[4..28].iter().position(|&b| b == 0).unwrap_or(24);
        let name = String::from_utf8_lossy(&pkt.body[4..4 + name_end]).to_string();
        let mut params = Vec::with_capacity(pcnt);
        for i in 0..pcnt {
            let off = 28 + i * opengp150_core::UserFxParamDesc::WIRE_LEN;
            if let Some(p) = pkt
                .body
                .get(off..off + opengp150_core::UserFxParamDesc::WIRE_LEN)
                .and_then(opengp150_core::UserFxParamDesc::decode)
            {
                params.push(p);
            }
        }
        Ok((occ, cat, name, params))
    }

    pub fn upload_user_fx(
        &mut self,
        slot: u16,
        ogfx_bytes: &[u8],
        mut on_progress: impl FnMut(f32, &str),
    ) -> Result<(), String> {
        opengp150_core::UserFxHeader::validate_package(ogfx_bytes)
            .map_err(|e| format!("Invalid .ogfx package: {e}"))?;
        let s = slot.min((opengp150_core::USER_FX_SLOTS - 1) as u16);
        self.bulk_transfer_with_progress(BulkTarget::UserFx, s, ogfx_bytes, &mut on_progress)?;
        Ok(())
    }

    pub fn classify_user_fx(
        &mut self,
        slot: u8,
        new_cat: u8,
    ) -> Result<opengp150_core::UserFxSlotSummary, String> {
        let cat = opengp150_core::user_fx_cat_normalize(new_cat);
        let pkt = self
            .command(
                3,
                opengp150_core::CMD_CUSTOM_USER_FX,
                &[2, slot.min(7), cat],
                true,
            )?
            .ok_or_else(|| "Missing User FX classify reply".to_string())?;
        opengp150_core::UserFxSlotSummary::decode(&pkt.body)
            .ok_or_else(|| "Invalid User FX classify reply".to_string())
    }

    pub fn delete_user_fx(
        &mut self,
        slot: u8,
    ) -> Result<opengp150_core::UserFxSlotSummary, String> {
        let pkt = self
            .command(3, opengp150_core::CMD_CUSTOM_USER_FX, &[3, slot.min(7)], true)?
            .ok_or_else(|| "Missing User FX delete reply".to_string())?;
        opengp150_core::UserFxSlotSummary::decode(&pkt.body)
            .ok_or_else(|| "Invalid User FX delete reply".to_string())
    }

    pub fn assign_user_fx(
        &mut self,
        slot: u8,
        chain_slot_0based: u8,
    ) -> Result<opengp150_core::UserFxSlotSummary, String> {
        let pkt = self
            .command(
                3,
                opengp150_core::CMD_CUSTOM_USER_FX,
                &[4, slot.min(7), chain_slot_0based.min(11)],
                true,
            )?
            .ok_or_else(|| "Missing User FX assign reply".to_string())?;
        opengp150_core::UserFxSlotSummary::decode(&pkt.body)
            .ok_or_else(|| "Invalid User FX assign reply".to_string())
    }

    pub fn fw_status(&mut self) -> Result<FwUpdateStatus, String> {
        self.custom_exchange(CMD_CUSTOM_FW_STATUS, &[], FwUpdateStatus::decode)
    }

    pub fn get_audio_cfg(&mut self) -> Result<AudioEngineConfig, String> {
        self.custom_exchange(CMD_CUSTOM_AUDIO_CFG, &[0], AudioEngineConfig::decode)
    }

    pub fn set_audio_cfg(&mut self, cfg: AudioEngineConfig) -> Result<AudioEngineConfig, String> {
        let req = encode_custom_write::<{ AudioEngineConfig::WIRE_LEN }>(|b| cfg.encode(b));
        self.custom_exchange(CMD_CUSTOM_AUDIO_CFG, &req, AudioEngineConfig::decode)
    }

    pub fn get_whitebox(&mut self) -> Result<WhiteboxSpec, String> {
        self.custom_exchange(CMD_CUSTOM_WHITEBOX, &[0], WhiteboxSpec::decode)
    }

    pub fn set_whitebox(&mut self, spec: &WhiteboxSpec) -> Result<WhiteboxSpec, String> {
        let req = encode_custom_write::<OWBX_WIRE_LEN>(|b| spec.encode(b));
        self.custom_exchange(CMD_CUSTOM_WHITEBOX, &req, WhiteboxSpec::decode)
    }

    pub fn send_raw_midi(&mut self, msg: &[u8]) -> Result<(), String> {
        match self {
            Self::Hardware(l) => l.send_raw_midi(msg),
            Self::Virtual(v) => v.send_raw_midi(msg),
        }
    }

    pub fn get_midi_diag(&mut self) -> Result<MidiDiagSnapshot, String> {
        self.custom_exchange(CMD_CUSTOM_MIDI_DIAG, &[0], MidiDiagSnapshot::decode)
    }

    pub fn get_stomp_config(&mut self) -> Result<(u8, [StompAssign; STOMP_SLOT_COUNT]), String> {
        self.custom_exchange(CMD_CUSTOM_MIDI_STOMP, &[0], decode_stomp_reply)
    }

    pub fn set_stomp_slot(
        &mut self,
        idx: usize,
        st: &StompAssign,
    ) -> Result<(u8, [StompAssign; STOMP_SLOT_COUNT]), String> {
        let mut req = [0u8; 2 + StompAssign::WIRE_LEN];
        req[0] = 1;
        req[1] = (idx.min(STOMP_SLOT_COUNT - 1)) as u8;
        st.encode(&mut req[2..]);
        self.custom_exchange(CMD_CUSTOM_MIDI_STOMP, &req, decode_stomp_reply)
    }

    pub fn set_footswitch_mode(
        &mut self,
        mode: u8,
    ) -> Result<(u8, [StompAssign; STOMP_SLOT_COUNT]), String> {
        self.custom_exchange(CMD_CUSTOM_MIDI_STOMP, &[3, mode.min(4)], decode_stomp_reply)
    }

    pub fn trigger_stomp(
        &mut self,
        idx: usize,
        pressed: bool,
    ) -> Result<(u8, [StompAssign; STOMP_SLOT_COUNT]), String> {
        self.custom_exchange(
            CMD_CUSTOM_MIDI_STOMP,
            &[4, (idx.min(STOMP_SLOT_COUNT - 1)) as u8, u8::from(pressed)],
            decode_stomp_reply,
        )
    }

    pub fn get_cc_maps(
        &mut self,
    ) -> Result<(MidiLearnState, [MidiCcParamMap; MIDI_CC_MAP_COUNT]), String> {
        self.custom_exchange(CMD_CUSTOM_MIDI_CC_MAP, &[0], decode_cc_map_reply)
    }

    pub fn set_cc_map(
        &mut self,
        idx: usize,
        m: &MidiCcParamMap,
    ) -> Result<(MidiLearnState, [MidiCcParamMap; MIDI_CC_MAP_COUNT]), String> {
        let mut req = [0u8; 2 + MidiCcParamMap::WIRE_LEN];
        req[0] = 1;
        req[1] = (idx.min(MIDI_CC_MAP_COUNT - 1)) as u8;
        m.encode(&mut req[2..]);
        self.custom_exchange(CMD_CUSTOM_MIDI_CC_MAP, &req, decode_cc_map_reply)
    }

    pub fn arm_midi_learn_stomp(
        &mut self,
        slot: u8,
    ) -> Result<(MidiLearnState, [MidiCcParamMap; MIDI_CC_MAP_COUNT]), String> {
        self.custom_exchange(
            CMD_CUSTOM_MIDI_CC_MAP,
            &[3, 1, slot.min((STOMP_SLOT_COUNT - 1) as u8)],
            decode_cc_map_reply,
        )
    }

    pub fn arm_midi_learn_param(
        &mut self,
        map_idx: u8,
        block_slot: u8,
        param_idx: u8,
    ) -> Result<(MidiLearnState, [MidiCcParamMap; MIDI_CC_MAP_COUNT]), String> {
        self.custom_exchange(
            CMD_CUSTOM_MIDI_CC_MAP,
            &[3, 2, map_idx.min((MIDI_CC_MAP_COUNT - 1) as u8), block_slot, param_idx.min(14)],
            decode_cc_map_reply,
        )
    }

    pub fn cancel_midi_learn(
        &mut self,
    ) -> Result<(MidiLearnState, [MidiCcParamMap; MIDI_CC_MAP_COUNT]), String> {
        self.custom_exchange(CMD_CUSTOM_MIDI_CC_MAP, &[3, 0], decode_cc_map_reply)
    }

    pub fn get_scenes(&mut self) -> Result<PresetScenes, String> {
        self.custom_exchange(CMD_CUSTOM_SCENES, &[0], PresetScenes::decode)
    }

    pub fn get_scene_sync(&mut self) -> Result<SceneSyncEvent, String> {
        self.custom_exchange(CMD_CUSTOM_SCENE_SYNC, &[0], SceneSyncEvent::decode)
    }

    pub fn select_scene(&mut self, scene_idx: u8) -> Result<PresetScenes, String> {
        self.custom_exchange(
            CMD_CUSTOM_SCENES,
            &[1, scene_idx.min(3)],
            PresetScenes::decode,
        )
    }

    pub fn set_scenes(&mut self, scenes: &PresetScenes) -> Result<PresetScenes, String> {
        let mut req = [0u8; 1 + PRESET_SCENES_WIRE_LEN];
        req[0] = 2;
        scenes.encode(&mut req[1..]);
        self.custom_exchange(CMD_CUSTOM_SCENES, &req, PresetScenes::decode)
    }

    pub fn copy_scene(&mut self, src: u8, dst: u8) -> Result<PresetScenes, String> {
        self.custom_exchange(
            CMD_CUSTOM_SCENES,
            &[3, src.min(3), dst.min(3)],
            PresetScenes::decode,
        )
    }

    pub fn reset_scene(&mut self, scene_idx: u8) -> Result<PresetScenes, String> {
        self.custom_exchange(
            CMD_CUSTOM_SCENES,
            &[4, scene_idx.min(3)],
            PresetScenes::decode,
        )
    }

    pub fn get_looper_status(&mut self) -> Result<LooperStatus, String> {
        self.custom_exchange(CMD_CUSTOM_LOOPER, &[0], LooperStatus::decode)
    }

    pub fn looper_action(&mut self, op: u8) -> Result<LooperStatus, String> {
        self.custom_exchange(CMD_CUSTOM_LOOPER, &[1, op], LooperStatus::decode)
    }

    pub fn set_looper_config(
        &mut self,
        level_pct: u8,
        feedback_pct: u8,
        post_fx: bool,
    ) -> Result<LooperStatus, String> {
        self.custom_exchange(
            CMD_CUSTOM_LOOPER,
            &[2, level_pct.min(100), feedback_pct.min(100), u8::from(post_fx)],
            LooperStatus::decode,
        )
    }

    fn send_htfw_frame(&mut self, sysex: &[u8]) -> Result<(), String> {
        match self {
            Self::Hardware(l) => l.send_htfw_frame(sysex),
            Self::Virtual(v) => v.send_htfw_frame(sysex),
        }
    }

    fn command_mode2(
        &mut self,
        sub: u8,
        cmd: u32,
        payload: &[u8],
        expect_reply: bool,
        timeout: Duration,
    ) -> Result<Option<Packet>, String> {
        match self {
            Self::Hardware(l) => l.command_with_timeout(sub, cmd, payload, expect_reply, true, timeout),
            Self::Virtual(v) => v.command(sub, cmd, payload, expect_reply),
        }
    }

    fn wait_reconnect_bootloader(&mut self, wait_before_poll: Duration) -> Result<(), String> {
        // Release the old CoreMIDI handles before the device drops off USB to enter bootloader.
        let dummy = Self::Virtual(VirtualFirmware::default());
        let old = std::mem::replace(self, dummy);
        drop(old);
        pump_os_midi_events(wait_before_poll);
        let deadline = Instant::now() + Duration::from_secs(25);
        while Instant::now() < deadline {
            pump_os_midi_events(Duration::from_millis(50));
            if let Ok(ports) = discover_ports()
                && ports.iter().any(|p| p.is_gp150)
                && let Ok(new_link) = Link::connect_with_timeout(None, Duration::from_millis(800))
            {
                if new_link.session_mode == Some(0) {
                    *self = Self::Hardware(new_link);
                    return Ok(());
                }
                // Still tearing down App Mode or endpoint not yet ready for CMD_SESSION_OPEN.
                drop(new_link);
            }
            pump_os_midi_events(Duration::from_millis(300));
        }
        Err("Timed out waiting for GP-150 USB Bootloader to re-enumerate".to_string())
    }

    /// Reboots a connected physical `OpenGP150-FW` pedal into the stock USB Bootloader (`0x84EF:0x0187`)
    /// and waits for USB-MIDI to re-enumerate.
    pub fn reboot_to_bootloader(&mut self) -> Result<(), String> {
        if self.is_virtual() {
            let _ = self.command_mode2(
                0x02,
                CMD_MODE2_FW_HEAD,
                &[0u8; 0x38],
                false,
                Duration::from_millis(500),
            )?;
            return Ok(());
        }
        let _ = self.command_mode2(
            0x02,
            CMD_MODE2_FW_HEAD,
            &[0u8; 0x38],
            false,
            Duration::from_millis(800),
        );
        self.wait_reconnect_bootloader(Duration::from_millis(2200))
    }

    /// Streams a verified `HTFW .bin` firmware package.
    ///
    /// Physical GP-150 USB Bootloader hardware (`0x84EF:0x0187`) uses Mode 2 framed updates
    /// (`0x00070` -> per-region `0x00020` / `0x00030` / `0x00050`, plus `0x00040` only on abort -> `0x00060`);
    /// `VirtualFirmware` preserves the `5868USB` nibble protocol path.
    pub fn flash_firmware_htfw(
        &mut self,
        bin_bytes: &[u8],
        mut on_progress: impl FnMut(f32, &str),
    ) -> Result<FwUpdateStatus, String> {
        let pkg = FirmwarePackage::parse(bin_bytes)?;
        let report = pkg.preflight();
        if !report.virtual_flash_allowed {
            return Err(format!(
                "HTFW package verification failed — refusing to flash: {}",
                report.blocking_reasons.join("; ")
            ));
        }
        if !self.is_virtual() && !report.hardware_flash_allowed {
            return Err(format!(
                "Refusing to flash {} onto physical GP-150 hardware (bricking guard): {}",
                pkg.device_name,
                report.blocking_reasons.join("; ")
            ));
        }

        if self.is_ble() {
            let app_region = pkg
                .regions
                .iter()
                .find(|r| r.kind == 0x62 && r.load_addr == 0x0003_8000)
                .ok_or_else(|| "OTA package missing verified 0x62 application region".to_string())?;
            on_progress(0.02, "Staging verified firmware over BLE...");
            let st = self.bulk_transfer_with_progress(
                BulkTarget::OtaApp,
                0,
                &app_region.data,
                &mut on_progress,
            )?;
            let expected = app_region.data.len() as u32;
            return Ok(FwUpdateStatus {
                state: if st.state == BulkState::ReadyToReboot { 3 } else { 2 },
                region_kind: 0x62,
                regions_done: 1,
                expected_len: expected,
                received_len: st.confirmed_offset,
                crc16: app_region.crc16_expected,
                chunks_rx: 1,
                ok: matches!(st.state, BulkState::Done | BulkState::ReadyToReboot),
            });
        }

        if !self.is_virtual() {
            if self.session_mode().is_none()
                && let Self::Hardware(l) = self
                && let Ok(Some(pkt)) = l.command(3, CMD_SESSION_OPEN, &[], true)
            {
                l.session_mode = pkt.body.get(4).copied();
            }
            if self.session_mode() != Some(0)
                && (self.session_mode() == Some(1) || self.custom_info().is_ok() || self.session_mode().is_none())
            {
                on_progress(0.005, "Rebooting GP-150 into USB Bootloader...");
                self.reboot_to_bootloader()?;
            }
            return self.flash_firmware_mode2(bin_bytes, &pkg, &mut on_progress);
        }

        let _ = stream_htfw_package(&pkg, |syx| self.send_htfw_frame(syx), &mut on_progress)?;
        self.fw_status()
    }

    fn flash_firmware_mode2(
        &mut self,
        bin_bytes: &[u8],
        pkg: &FirmwarePackage,
        on_progress: &mut impl FnMut(f32, &str),
    ) -> Result<FwUpdateStatus, String> {
        let head = build_mode2_fw_head(bin_bytes)?;
        on_progress(0.01, "Sending HTFW package header (Mode 2 0x00070)...");
        let send_head = |link: &mut Self| -> Result<(), String> {
            let pkt = link.command_mode2(
                0,
                CMD_MODE2_FW_HEAD,
                &head,
                false,
                Duration::from_millis(5000),
            )?;
            validate_mode2_step_reply("package header", CMD_MODE2_FW_HEAD, pkt.as_ref(), false)
        };
        if let Err(first_err) = send_head(self) {
            // Clear any stale aborted bootloader update state and retry header once cleanly.
            let _ = self.command_mode2(
                0,
                CMD_MODE2_FW_CLOSE,
                &[0x40, 0x00, 0x02, 0x00],
                false,
                Duration::from_millis(400),
            );
            std::thread::sleep(Duration::from_millis(100));
            on_progress(0.015, "Retrying HTFW package header (Mode 2 0x00070)...");
            if send_head(self).is_err() {
                return Err(first_err);
            }
        }
        if self.session_mode() == Some(1) {
            on_progress(
                0.02,
                "Target was in Application Mode; waiting for Bootloader re-enumeration...",
            );
            self.wait_reconnect_bootloader(Duration::from_millis(2200))?;
            on_progress(0.03, "Re-sending HTFW package header (Mode 2 0x00070)...");
            send_head(self)?;
        }

        let mut reboot_retried = false;
        let res = run_mode2_flash_sequence_checked(
            bin_bytes,
            pkg,
            |sub, cmd, payload, expect_reply, timeout| {
                let res = self.command_mode2(sub, cmd, payload, expect_reply, timeout);
                if let Err(ref e) = res
                    && !reboot_retried
                    && cmd == CMD_MODE2_FW_SPEC
                    && e.contains("timed out")
                {
                    reboot_retried = true;
                    self.wait_reconnect_bootloader(Duration::from_millis(2200))?;
                    send_head(self)?;
                    return self.command_mode2(sub, cmd, payload, expect_reply, timeout);
                }
                res
            },
            false,
            Some(18),
            on_progress,
        );
        if let Ok(st) = res {
            // Allow CoreMIDI to drain the final 0x00060 packet before the CLI exits and drops handles.
            std::thread::sleep(Duration::from_millis(200));
            return Ok(st);
        }
        res
    }
}

/// Runs the Mode 2 region-programming command sequence (`0x00020` -> `0x00030`* -> `0x00050`, sending
/// `0x00040` ONLY on error to abort, and ending with `0x00060`) against any Mode 2 transport closure.
pub fn run_mode2_flash_sequence<F>(
    bin_bytes: &[u8],
    pkg: &FirmwarePackage,
    send_cmd: F,
    send_head_first: bool,
    on_progress: &mut impl FnMut(f32, &str),
) -> Result<FwUpdateStatus, String>
where
    F: FnMut(u8, u32, &[u8], bool, Duration) -> Result<Option<Packet>, String>,
{
    run_mode2_flash_sequence_checked(bin_bytes, pkg, send_cmd, send_head_first, None, on_progress)
}

/// Same as `run_mode2_flash_sequence`, with optional `min_erase_ms` hardware write-protect detection
/// (if every full 4 KiB erase+program block finishes faster than physical NOR flash allowably can,
/// aborts cleanly with `CMD_MODE2_FW_CLOSE` and directs the user to SDP flash inspection/unlock).
pub fn run_mode2_flash_sequence_checked<F>(
    bin_bytes: &[u8],
    pkg: &FirmwarePackage,
    mut send_cmd: F,
    send_head_first: bool,
    min_erase_ms: Option<u64>,
    on_progress: &mut impl FnMut(f32, &str),
) -> Result<FwUpdateStatus, String>
where
    F: FnMut(u8, u32, &[u8], bool, Duration) -> Result<Option<Packet>, String>,
{
    let total_bytes: usize = pkg.regions.iter().map(|r| r.data.len()).sum();
    let total_blocks: usize = pkg
        .regions
        .iter()
        .map(|r| r.data.len().div_ceil(MODE2_FW_BLOCK_SIZE))
        .sum();

    if send_head_first {
        on_progress(0.01, "Sending HTFW package header (Mode 2 0x00070)...");
        let head = build_mode2_fw_head(bin_bytes)?;
        let head_pkt = send_cmd(
            0,
            CMD_MODE2_FW_HEAD,
            &head,
            false,
            Duration::from_millis(5000),
        )?;
        validate_mode2_step_reply("package header", CMD_MODE2_FW_HEAD, head_pkt.as_ref(), false)?;
    }

    let mut sent_bytes = 0usize;
    let mut combined_crc_buf = Vec::with_capacity(total_bytes);
    let mut full_4k_blocks = 0usize;
    let mut fast_4k_blocks = 0usize;
    let mut total_4k_ms = 0u64;
    let mut max_spec_ms = 0u64;
    let mut max_verify_ms = 0u64;
    for (ri, r) in pkg.regions.iter().enumerate() {
        let pct_base = if total_bytes == 0 {
            0.05
        } else {
            0.05 + 0.90 * (sent_bytes as f32 / total_bytes as f32)
        };
        on_progress(
            pct_base,
            &format!(
                "Region {}/{}: preparing/erasing ({} bytes @ 0x{:08x})...",
                ri + 1,
                pkg.regions.len(),
                r.data.len(),
                r.load_addr
            ),
        );

        let region_res: Result<(), String> = (|| {
            let spec = build_mode2_region_spec(
                u16::from(r.kind),
                r.crc16_expected,
                u16::from(r.pad),
                r.load_addr,
                r.data.len() as u32,
            );
            let t_spec = Instant::now();
            let spec_pkt = send_cmd(
                1,
                CMD_MODE2_FW_SPEC,
                &spec,
                true,
                Duration::from_millis(15000),
            )?;
            let spec_ms = t_spec.elapsed().as_millis() as u64;
            max_spec_ms = max_spec_ms.max(spec_ms);
            validate_mode2_step_reply(
                &format!("region {}/{} spec", ri + 1, pkg.regions.len()),
                CMD_MODE2_FW_SPEC,
                spec_pkt.as_ref(),
                true,
            )?;

            let reg_blocks = r.data.len().div_ceil(MODE2_FW_BLOCK_SIZE);
            for (bi, chunk) in r.data.chunks(MODE2_FW_BLOCK_SIZE).enumerate() {
                let block_idx = u16::try_from(bi + 1)
                    .map_err(|_| format!("region block index {} overflows u16", bi + 1))?;
                let payload = build_mode2_fw_block(block_idx, chunk);
                let mut block_res = Ok(None);
                let t0 = Instant::now();
                for attempt in 0..3 {
                    if attempt > 0 {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    block_res = send_cmd(
                        1,
                        CMD_MODE2_FW_BLOCK,
                        &payload,
                        true,
                        Duration::from_millis(8000),
                    );
                    match &block_res {
                        Ok(_) => break,
                        Err(e) if attempt < 2 && (e.contains("timed out") || e.contains("NACK")) => {
                            continue;
                        }
                        Err(_) => break,
                    }
                }
                let elapsed_ms = t0.elapsed().as_millis() as u64;
                let block_pkt = block_res?;
                validate_mode2_step_reply(
                    &format!(
                        "region {}/{} block {}/{}",
                        ri + 1,
                        pkg.regions.len(),
                        bi + 1,
                        reg_blocks
                    ),
                    CMD_MODE2_FW_BLOCK,
                    block_pkt.as_ref(),
                    true,
                )?;
                if chunk.len() == MODE2_FW_BLOCK_SIZE {
                    full_4k_blocks += 1;
                    total_4k_ms += elapsed_ms;
                    if let Some(thresh) = min_erase_ms
                        && elapsed_ms < thresh
                    {
                        fast_4k_blocks += 1;
                    }
                }
                sent_bytes += chunk.len();
                combined_crc_buf.extend_from_slice(chunk);
                let pct = if total_bytes == 0 {
                    0.95
                } else {
                    0.05 + 0.90 * (sent_bytes as f32 / total_bytes as f32)
                };
                on_progress(
                    pct,
                    &format!(
                        "Flashing region {}/{} block {}/{} ({}/{} B)",
                        ri + 1,
                        pkg.regions.len(),
                        bi + 1,
                        reg_blocks,
                        sent_bytes,
                        total_bytes
                    ),
                );
            }

            on_progress(
                0.96,
                &format!("Verifying region {}/{}...", ri + 1, pkg.regions.len()),
            );
            let t_verify = Instant::now();
            let verify_pkt = send_cmd(
                1,
                CMD_MODE2_FW_VERIFY,
                &[0x50, 0x00, 0x02, 0x00],
                true,
                Duration::from_millis(10000),
            )?;
            let verify_ms = t_verify.elapsed().as_millis() as u64;
            max_verify_ms = max_verify_ms.max(verify_ms);
            validate_mode2_step_reply(
                &format!("region {}/{} verification", ri + 1, pkg.regions.len()),
                CMD_MODE2_FW_VERIFY,
                verify_pkt.as_ref(),
                true,
            )?;
            Ok(())
        })();

        if let Err(err) = region_res {
            // Stock GP-150 Suite (0x2047c4..0x204838) sends CMD_MODE2_FW_CLOSE (0x00040) ONLY on failure to abort.
            let _ = send_cmd(
                0,
                CMD_MODE2_FW_CLOSE,
                &[0x40, 0x00, 0x02, 0x00],
                false,
                Duration::from_millis(500),
            );
            return Err(err);
        }
    }

    if let Some(thresh) = min_erase_ms
        && max_spec_ms < 100
        && max_verify_ms < 100
        && full_4k_blocks >= 4
        && fast_4k_blocks == full_4k_blocks
    {
        let avg_ms = total_4k_ms / full_4k_blocks.max(1) as u64;
        let _ = send_cmd(
            0,
            CMD_MODE2_FW_CLOSE,
            &[0x40, 0x00, 0x02, 0x00],
            false,
            Duration::from_millis(500),
        );
        return Err(format!(
            "Hardware SPI NOR flash appears write-protected: all {full_4k_blocks} 4 KiB erase+program blocks completed in avg {avg_ms} ms (< {thresh} ms physical NOR minimum), so flash was not modified. Inspect/unlock SR1/SR2 via SDP (`opengp150 --sdp-flash-inspect`, then `--sdp-flash-unlock`) before flashing."
        ));
    }

    on_progress(0.99, "Finalizing Mode 2 firmware update (0x00060)...");
    let _ = send_cmd(
        0,
        CMD_MODE2_FW_FINISH,
        &[0x60, 0x00, 0x02, 0x00],
        false,
        Duration::from_millis(5000),
    )?;
    on_progress(1.0, "Flash complete");

    Ok(FwUpdateStatus {
        state: 3,
        region_kind: pkg.regions.last().map(|r| r.kind).unwrap_or(0),
        regions_done: pkg.regions.len() as u8,
        ok: true,
        expected_len: total_bytes as u32,
        received_len: total_bytes as u32,
        crc16: crc16_modbus(&combined_crc_buf),
        chunks_rx: (total_blocks & 0xFFFF) as u16,
    })
}

/// Encodes and streams a verified `FirmwarePackage` using the `5868USB` SysEx HTFW framing:
/// `0x11 0x60` -> per region: `0x11 0x61` (`[kind, 0, 0, 0, chunks, 2+len]`), `0xFF` 19-byte nibble
/// chunks starting with `[0x11, kind]`, `0x11 0x6E` region end -> `0x11 0x6E 0x6E 0x00` finish.
pub fn stream_htfw_package(
    pkg: &FirmwarePackage,
    mut emit_frame: impl FnMut(&[u8]) -> Result<(), String>,
    mut on_progress: impl FnMut(f32, &str),
) -> Result<(usize, usize, u16), String> {
    let total_payload_bytes: usize = pkg.regions.iter().map(|r| r.data.len()).sum::<usize>().max(1);
    on_progress(0.0, "Entering HTFW update mode (0x11 0x60)...");
    emit_frame(&encode_ht_midi_frame(0x01, 0x00, &[0x11, 0x60])?)?;

    let mut sent_payload_bytes = 0usize;
    let mut total_chunks = 0usize;
    let mut payload_crc_stream = Vec::new();
    for r in &pkg.regions {
        let meta = build_htfw_region_start(r.kind, r.data.len());
        on_progress(
            sent_payload_bytes as f32 / total_payload_bytes as f32,
            &format!(
                "Staging region #{} (kind=0x{:02x}, {} B + 2 B hdr)...",
                r.index,
                r.kind,
                r.data.len()
            ),
        );
        emit_frame(&encode_ht_midi_frame(0x01, 0x00, &meta)?)?;

        let mut region_wire = Vec::with_capacity(2 + r.data.len());
        region_wire.push(0x11);
        region_wire.push(r.kind);
        region_wire.extend_from_slice(&r.data);
        payload_crc_stream.extend_from_slice(&r.data);

        for (seq, chunk) in region_wire.chunks(HTFW_NIBBLE_CHUNK).enumerate() {
            emit_frame(&encode_ht_midi_frame(0xFF, (seq & 0xFF) as u8, chunk)?)?;
            total_chunks += 1;
            let payload_in_chunk = if seq == 0 {
                chunk.len().saturating_sub(2)
            } else {
                chunk.len()
            };
            sent_payload_bytes += payload_in_chunk;
            if seq % 32 == 0 || sent_payload_bytes == total_payload_bytes {
                on_progress(
                    sent_payload_bytes as f32 / total_payload_bytes as f32,
                    &format!("Streaming {sent_payload_bytes}/{total_payload_bytes} B"),
                );
            }
        }
        emit_frame(&encode_ht_midi_frame(0x01, 0x00, &[0x11, 0x6E, r.kind, 0x00])?)?;
    }

    emit_frame(&encode_ht_midi_frame(0x01, 0x00, &[0x11, 0x6E, 0x6E, 0x00])?)?;
    on_progress(1.0, "HTFW stream verified and committed.");
    let actual_payload_bytes: usize = pkg.regions.iter().map(|r| r.data.len()).sum();
    Ok((
        total_chunks,
        actual_payload_bytes,
        crc16_modbus(&payload_crc_stream),
    ))
}
