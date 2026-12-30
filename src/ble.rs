// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 — Native cross-platform Bluetooth LE MIDI transport (`btleplug`: CoreBluetooth / WinRT / BlueZ).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

use btleplug::api::{Central, CharPropFlags, Characteristic, Manager as _, Peripheral as _, ScanFilter, WriteType};
use btleplug::platform::{Adapter, Manager, Peripheral};
use futures::stream::StreamExt;
use opengp150_core::bt_proto::BleMidiParser;
use tokio::runtime::Runtime;
use uuid::Uuid;

use crate::link::looks_like_gp150;
use crate::protocol::{Parser, RxEvent};

pub const BLE_MIDI_SERVICE_UUID_STR: &str = "03b80e5a-ede8-4b33-a751-6ce34ec4c700";
pub const BLE_MIDI_CHAR_UUID_STR: &str = "7772e5db-3868-4112-a1a9-f2669d106bf3";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BleDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_gp150: bool,
}

/// Global cooperative shutdown flag so BLE/USB background tasks and transports exit in `< 200 ms`
/// without ever deadlocking AppKit / Win32 main-thread teardown.
static SHUTDOWN_FLAG: AtomicBool = AtomicBool::new(false);

/// Signals all BLE workers and in-flight operations to abort immediately on app exit.
pub fn signal_shutdown() {
    SHUTDOWN_FLAG.store(true, Ordering::SeqCst);
}

/// Clears the shutdown flag (used in unit tests).
pub fn reset_shutdown() {
    SHUTDOWN_FLAG.store(false, Ordering::SeqCst);
}

/// Returns true once application shutdown has been requested.
#[inline]
pub fn is_shutting_down() -> bool {
    SHUTDOWN_FLAG.load(Ordering::Acquire)
}

/// Coalesces rapid parameter edits (e.g., slider/knob drags) to a bounded rate (`min_interval`,
/// typically `33 ms` = ~30 Hz) while guaranteeing the exact final value is flushed on release.
#[derive(Debug)]
pub struct ParamCoalescer {
    min_interval: Duration,
    last_sent: HashMap<(u8, u8), Instant>,
    pending: HashMap<(u8, u8), (u32, f32)>,
}

impl ParamCoalescer {
    pub fn new(min_interval: Duration) -> Self {
        Self {
            min_interval,
            last_sent: HashMap::new(),
            pending: HashMap::new(),
        }
    }

    /// Submits a parameter update. Returns `Some((slot, effect_id, param_idx, value))` immediately
    /// if the rate limit allows sending now; otherwise coalesces it for the next flush tick.
    pub fn submit(
        &mut self,
        slot: u8,
        effect_id: u32,
        param_idx: u8,
        value: f32,
        now: Instant,
    ) -> Option<(u8, u32, u8, f32)> {
        let key = (slot, param_idx);
        let ready = self
            .last_sent
            .get(&key)
            .is_none_or(|t| now.saturating_duration_since(*t) >= self.min_interval);
        if ready {
            self.pending.remove(&key);
            self.last_sent.insert(key, now);
            Some((slot, effect_id, param_idx, value))
        } else {
            self.pending.insert(key, (effect_id, value));
            None
        }
    }

    /// Drains any pending updates whose rate-limit interval has elapsed (`force = true` flushes all
    /// immediately, e.g., on pointer release or commit).
    pub fn drain_ready(&mut self, now: Instant, force: bool) -> Vec<(u8, u32, u8, f32)> {
        let mut ready_keys = Vec::new();
        for &key in self.pending.keys() {
            let ok = force
                || self
                    .last_sent
                    .get(&key)
                    .is_none_or(|t| now.saturating_duration_since(*t) >= self.min_interval);
            if ok {
                ready_keys.push(key);
            }
        }
        let mut out = Vec::with_capacity(ready_keys.len());
        for key in ready_keys {
            if let Some((effect_id, value)) = self.pending.remove(&key) {
                self.last_sent.insert(key, now);
                out.push((key.0, effect_id, key.1, value));
            }
        }
        out
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }
}

fn ble_runtime() -> Result<&'static Runtime, String> {
    static RT: OnceLock<Result<Runtime, String>> = OnceLock::new();
    match RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("opengp150-ble")
            .build()
            .map_err(|e| format!("BLE async runtime init failed: {e}"))
    }) {
        Ok(rt) => Ok(rt),
        Err(e) => Err(e.clone()),
    }
}

pub fn ble_chunk_size() -> usize {
    #[cfg(target_os = "windows")]
    const DEFAULT_BLE_CHUNK: usize = 96;
    #[cfg(not(target_os = "windows"))]
    const DEFAULT_BLE_CHUNK: usize = 120;
    std::env::var("OPENGP150_BLE_CHUNK")
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .map(|n| n.clamp(20, 512))
        .unwrap_or(DEFAULT_BLE_CHUNK)
}

#[inline]
fn ble_inter_packet_gap(multi_pkt: bool) -> Duration {
    #[cfg(target_os = "windows")]
    {
        if multi_pkt {
            Duration::from_millis(12)
        } else {
            Duration::from_millis(8)
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if multi_pkt {
            Duration::from_millis(10)
        } else {
            Duration::from_millis(6)
        }
    }
}

#[inline]
fn preferred_write_type(ch: &Characteristic) -> WriteType {
    if ch.properties.contains(CharPropFlags::WRITE_WITHOUT_RESPONSE) {
        WriteType::WithoutResponse
    } else {
        WriteType::WithResponse
    }
}

#[inline]
fn can_fallback_write_with_response(ch: &Characteristic) -> bool {
    ch.properties.contains(CharPropFlags::WRITE)
}

async fn write_ble_with_fallback(
    peripheral: &Peripheral,
    midi_char: &Characteristic,
    pkt: &[u8],
    force_with_response: &AtomicBool,
    timeout: Duration,
) -> Result<(), String> {
    let wt = if force_with_response.load(Ordering::Relaxed) {
        WriteType::WithResponse
    } else {
        preferred_write_type(midi_char)
    };
    let res = tokio::time::timeout(timeout, peripheral.write(midi_char, pkt, wt))
        .await
        .map_err(|_| "BLE MIDI write timed out".to_string())?;
    match res {
        Ok(()) => Ok(()),
        Err(e)
            if wt == WriteType::WithoutResponse
                && can_fallback_write_with_response(midi_char) =>
        {
            force_with_response.store(true, Ordering::Relaxed);
            tokio::time::timeout(
                timeout,
                peripheral.write(midi_char, pkt, WriteType::WithResponse),
            )
            .await
            .map_err(|_| "BLE MIDI WriteWithResponse fallback timed out".to_string())?
            .map_err(|e2| format!("BLE MIDI write failed (WithoutResponse: {e}; WithResponse: {e2})"))
        }
        Err(e) => Err(format!("BLE MIDI write failed: {e}")),
    }
}

/// Packs one raw MIDI message (SysEx `F0..F7` or short 1..3-byte channel/real-time message)
/// into RFC 7612 BLE-MIDI packets capped at `max_pkt_len` bytes.
pub fn pack_ble_midi_packets(raw_midi: &[u8], max_pkt_len: usize) -> Vec<Vec<u8>> {
    if raw_midi.is_empty() {
        return Vec::new();
    }
    let mtu = max_pkt_len.max(6);

    if raw_midi.first() == Some(&0xF0) && raw_midi.last() == Some(&0xF7) && raw_midi.len() >= 2 {
        let body = &raw_midi[1..raw_midi.len() - 1];
        if 5 + body.len() <= mtu {
            let mut pkt = Vec::with_capacity(5 + body.len());
            pkt.push(0x80);
            pkt.push(0x80);
            pkt.push(0xF0);
            pkt.extend_from_slice(body);
            pkt.push(0x80);
            pkt.push(0xF7);
            return vec![pkt];
        }

        let mut packets = Vec::new();
        let first_take = (mtu - 3).min(body.len());
        let mut first = Vec::with_capacity(3 + first_take);
        first.push(0x80);
        first.push(0x80);
        first.push(0xF0);
        first.extend_from_slice(&body[..first_take]);
        packets.push(first);

        let mut pos = first_take;
        while body.len().saturating_sub(pos) > mtu.saturating_sub(3) {
            let take = (mtu - 1).min(body.len() - pos);
            let mut cont = Vec::with_capacity(1 + take);
            cont.push(0x80);
            cont.extend_from_slice(&body[pos..pos + take]);
            packets.push(cont);
            pos += take;
        }

        let rem = &body[pos..];
        let mut tail = Vec::with_capacity(3 + rem.len());
        tail.push(0x80);
        tail.extend_from_slice(rem);
        tail.push(0x80);
        tail.push(0xF7);
        packets.push(tail);
        return packets;
    }

    let mut pkt = Vec::with_capacity(2 + raw_midi.len());
    pkt.push(0x80);
    pkt.push(0x80);
    pkt.extend_from_slice(raw_midi);
    vec![pkt]
}

async fn get_default_adapter() -> Result<Adapter, String> {
    let mgr = Manager::new()
        .await
        .map_err(|e| format!("Bluetooth LE manager error: {e}"))?;
    let adapters = mgr
        .adapters()
        .await
        .map_err(|e| format!("Bluetooth LE adapter query failed: {e}"))?;
    adapters
        .into_iter()
        .next()
        .ok_or_else(|| "No Bluetooth LE adapter found on this system.".to_string())
}

async fn find_ble_candidates(
    adapter: &Adapter,
    scan_duration: Duration,
) -> Result<Vec<(Peripheral, BleDeviceInfo)>, String> {
    let midi_svc = Uuid::parse_str(BLE_MIDI_SERVICE_UUID_STR).map_err(|e| e.to_string())?;
    tokio::time::timeout(Duration::from_secs(5), adapter.start_scan(ScanFilter::default()))
        .await
        .map_err(|_| "BLE scan start timed out (check Bluetooth adapter state)".to_string())?
        .map_err(|e| format!("BLE scan start failed (check Bluetooth permissions): {e}"))?;
    tokio::time::sleep(scan_duration).await;
    let _ = tokio::time::timeout(Duration::from_secs(3), adapter.stop_scan()).await;

    let peripherals = tokio::time::timeout(Duration::from_secs(4), adapter.peripherals())
        .await
        .map_err(|_| "BLE peripheral listing timed out".to_string())?
        .map_err(|e| format!("BLE peripheral listing failed: {e}"))?;

    let mut out = Vec::new();
    for p in peripherals {
        let Ok(Ok(Some(props))) = tokio::time::timeout(Duration::from_secs(2), p.properties()).await else {
            continue;
        };
        let raw_name = props.local_name.unwrap_or_default();
        let has_midi_svc = props.services.contains(&midi_svc);
        let is_gp = looks_like_gp150(&raw_name);
        let name_looks_midi = {
            let lower = raw_name.to_ascii_lowercase();
            lower.contains("midi") || lower.contains("ble") || lower.contains("gp-")
        };
        if has_midi_svc || is_gp || name_looks_midi {
            let id = p.id().to_string();
            let display = if raw_name.is_empty() {
                format!("BLE Device ({id})")
            } else {
                raw_name
            };
            out.push((
                p,
                BleDeviceInfo {
                    id,
                    name: display,
                    is_gp150: is_gp,
                },
            ));
        }
    }
    out.sort_by_key(|(_, info)| !info.is_gp150);
    Ok(out)
}

/// Scans for nearby Bluetooth LE MIDI peripherals (including `GP-150 BLE`).
pub fn scan_ble_devices(duration: Duration) -> Result<Vec<BleDeviceInfo>, String> {
    let rt = ble_runtime()?;
    rt.block_on(async move {
        let adapter = get_default_adapter().await?;
        let found = find_ble_candidates(&adapter, duration).await?;
        Ok(found.into_iter().map(|(_, info)| info).collect())
    })
}

/// Scans for external wireless BT MIDI foot controllers (excluding GP-150 peripherals).
pub fn scan_ble_controllers(duration: Duration) -> Result<Vec<BleDeviceInfo>, String> {
    let mut all = scan_ble_devices(duration)?;
    all.retain(|d| !d.is_gp150);
    Ok(all)
}

/// Connects to any standard MMA BLE MIDI wireless foot controller (`03B80E5A-...`) and streams
/// decoded short raw MIDI events (CC, PC, Note, Real-Time) for immediate forwarding to the GP-150.
pub struct BleMidiBridge {
    pub device_name: String,
    peripheral: Peripheral,
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
    _worker: Option<tokio::task::JoinHandle<()>>,
}

impl BleMidiBridge {
    pub fn connect(filter: Option<&str>, tx: mpsc::Sender<Vec<u8>>) -> Result<Self, String> {
        let rt = ble_runtime()?;
        let filter_owned = filter.map(str::to_string);
        rt.block_on(async move {
            let adapter = get_default_adapter().await?;
            let midi_char_uuid =
                Uuid::parse_str(BLE_MIDI_CHAR_UUID_STR).map_err(|e| e.to_string())?;
            let mut candidates =
                find_ble_candidates(&adapter, Duration::from_millis(2400)).await?;
            candidates.retain(|(_, info)| !info.is_gp150);
            if let Some(ref f) = filter_owned {
                let fl = f.to_ascii_lowercase();
                if let Some(pos) = candidates.iter().position(|(_, info)| {
                    info.name == *f
                        || info.id == *f
                        || info.name.to_ascii_lowercase().contains(&fl)
                        || info.id.to_ascii_lowercase().contains(&fl)
                }) {
                    let chosen = candidates.swap_remove(pos);
                    candidates = vec![chosen];
                } else {
                    candidates.clear();
                }
            }
            let (peripheral, info) = candidates.into_iter().next().ok_or_else(|| {
                match filter_owned {
                    Some(f) => format!("No BT MIDI controller matching '{f}' found."),
                    None => "No external BT MIDI foot controller found nearby.".to_string(),
                }
            })?;

            let is_conn = tokio::time::timeout(Duration::from_secs(3), peripheral.is_connected())
                .await
                .map_err(|_| "BLE state check timed out".to_string())?
                .map_err(|e| format!("BLE state check failed: {e}"))?;
            if !is_conn {
                tokio::time::timeout(Duration::from_secs(10), peripheral.connect())
                    .await
                    .map_err(|_| format!("BLE connect to '{}' timed out", info.name))?
                    .map_err(|e| format!("BLE connect to '{}' failed: {e}", info.name))?;
            }
            tokio::time::timeout(Duration::from_secs(10), peripheral.discover_services())
                .await
                .map_err(|_| format!("BLE GATT discovery timed out on '{}'", info.name))?
                .map_err(|e| format!("BLE GATT discovery failed: {e}"))?;
            let midi_char = peripheral
                .characteristics()
                .into_iter()
                .find(|c| c.uuid == midi_char_uuid)
                .ok_or_else(|| {
                    format!("'{}' has no BLE-MIDI characteristic ({BLE_MIDI_CHAR_UUID_STR}).", info.name)
                })?;
            let mut notif_stream = tokio::time::timeout(Duration::from_secs(5), peripheral.notifications())
                .await
                .map_err(|_| "BLE notification stream timed out".to_string())?
                .map_err(|e| format!("BLE notification stream failed: {e}"))?;
            tokio::time::timeout(Duration::from_secs(5), peripheral.subscribe(&midi_char))
                .await
                .map_err(|_| "BLE MIDI subscribe timed out".to_string())?
                .map_err(|e| format!("BLE MIDI subscribe failed: {e}"))?;

            let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();
            let handle = tokio::spawn(async move {
                let mut ble_parser = BleMidiParser::new();
                let mut midi_parser = opengp150_core::midi::MidiByteParser::new();
                loop {
                    tokio::select! {
                        _ = &mut shutdown_rx => break,
                        maybe = notif_stream.next() => {
                            let Some(notif) = maybe else { break; };
                            if notif.uuid != midi_char_uuid || notif.value.is_empty() {
                                continue;
                            }
                            let mut raw_stream = Vec::new();
                            ble_parser.feed_bytes_raw(
                                &notif.value,
                                |b| raw_stream.push(b),
                                |_| {},
                            );
                            for b in raw_stream {
                                if let Some(msg) = midi_parser.feed_byte(b) {
                                    let (s, d1, d2) = msg.raw_triplet();
                                    let pkt = if s >= 0xF8 {
                                        vec![s]
                                    } else if (s & 0xF0) == 0xC0 || (s & 0xF0) == 0xD0 {
                                        vec![s, d1]
                                    } else {
                                        vec![s, d1, d2]
                                    };
                                    let _ = tx.send(pkt);
                                }
                            }
                        }
                    }
                }
            });

            Ok(Self {
                device_name: info.name,
                peripheral,
                shutdown_tx: Some(shutdown_tx),
                _worker: Some(handle),
            })
        })
    }
}

impl Drop for BleMidiBridge {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(h) = self._worker.take() {
            h.abort();
        }
        if let Ok(rt) = ble_runtime() {
            let p = self.peripheral.clone();
            rt.spawn(async move {
                let _ = tokio::time::timeout(Duration::from_millis(150), p.disconnect()).await;
            });
        }
    }
}

pub struct BleMidiTransport {
    pub device_name: String,
    peripheral: Peripheral,
    midi_char: Characteristic,
    force_with_response: Arc<AtomicBool>,
    last_tx: Arc<tokio::sync::Mutex<Option<tokio::time::Instant>>>,
    tx_queue: Option<tokio::sync::mpsc::UnboundedSender<Vec<u8>>>,
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
    _worker: Option<tokio::task::JoinHandle<()>>,
    _tx_worker: Option<tokio::task::JoinHandle<()>>,
}

impl BleMidiTransport {
    pub fn connect(
        filter: Option<&str>,
        tx: mpsc::Sender<Result<RxEvent, String>>,
        last_rx_tag: Arc<AtomicU8>,
    ) -> Result<Self, String> {
        let rt = ble_runtime()?;
        let filter_owned = filter.map(str::to_string);
        rt.block_on(async move {
            let adapter = get_default_adapter().await?;
            let midi_char_uuid =
                Uuid::parse_str(BLE_MIDI_CHAR_UUID_STR).map_err(|e| e.to_string())?;

            let mut candidates =
                find_ble_candidates(&adapter, Duration::from_millis(2400)).await?;
            if let Some(ref f) = filter_owned {
                let fl = f.to_ascii_lowercase();
                if let Some(pos) = candidates.iter().position(|(_, info)| {
                    info.name == *f
                        || info.id == *f
                        || info.name.to_ascii_lowercase().contains(&fl)
                        || info.id.to_ascii_lowercase().contains(&fl)
                }) {
                    let chosen = candidates.swap_remove(pos);
                    candidates = vec![chosen];
                } else {
                    candidates.clear();
                }
            }

            let (peripheral, info) = candidates
                .into_iter()
                .find(|(_, info)| filter_owned.is_some() || info.is_gp150)
                .ok_or_else(|| match filter_owned {
                    Some(f) => format!("No matching BLE MIDI device found for '{f}'. Ensure GP-150 Bluetooth is ON."),
                    None => "No GP-150 BLE MIDI peripheral found. Enable Bluetooth on the GP-150 (GLOBAL SETUP -> Bluetooth ON) and retry.".to_string(),
                })?;

            let is_conn = tokio::time::timeout(Duration::from_secs(3), peripheral.is_connected())
                .await
                .map_err(|_| "BLE state check timed out".to_string())?
                .map_err(|e| format!("BLE state check failed: {e}"))?;
            if !is_conn {
                tokio::time::timeout(Duration::from_secs(10), peripheral.connect())
                    .await
                    .map_err(|_| format!("BLE connect to '{}' timed out", info.name))?
                    .map_err(|e| format!("BLE connect to '{}' failed: {e}", info.name))?;
            }
            tokio::time::timeout(Duration::from_secs(10), peripheral.discover_services())
                .await
                .map_err(|_| format!("BLE GATT discovery timed out on '{}'", info.name))?
                .map_err(|e| format!("BLE GATT discovery failed: {e}"))?;

            let midi_char = peripheral
                .characteristics()
                .into_iter()
                .find(|c| c.uuid == midi_char_uuid)
                .ok_or_else(|| {
                    format!(
                        "'{}' does not expose standard BLE-MIDI characteristic ({BLE_MIDI_CHAR_UUID_STR}).",
                        info.name
                    )
                })?;

            let mut notif_stream = tokio::time::timeout(Duration::from_secs(5), peripheral.notifications())
                .await
                .map_err(|_| "BLE notification stream timed out".to_string())?
                .map_err(|e| format!("BLE notification stream failed: {e}"))?;
            tokio::time::timeout(Duration::from_secs(5), peripheral.subscribe(&midi_char))
                .await
                .map_err(|_| "BLE MIDI subscribe timed out".to_string())?
                .map_err(|e| format!("BLE MIDI subscribe failed: {e}"))?;
            tokio::time::sleep(Duration::from_millis(80)).await;

            let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();
            let trace_midi = std::env::var_os("OPENGP150_TRACE_MIDI").is_some();
            let handle = tokio::spawn(async move {
                let mut ble_parser = BleMidiParser::new();
                let mut syx_parser = Parser::default();
                loop {
                    tokio::select! {
                        _ = &mut shutdown_rx => break,
                        maybe = notif_stream.next() => {
                            let Some(notif) = maybe else {
                                if !is_shutting_down() {
                                    let _ = tx.send(Err("BLE MIDI notification stream closed (device disconnected or subscription dropped) — please reconnect.".to_string()));
                                }
                                break;
                            };
                            if notif.uuid != midi_char_uuid || notif.value.is_empty() {
                                continue;
                            }
                            if trace_midi {
                                eprintln!("[BLE RX {}B] {:02x?}", notif.value.len(), notif.value);
                            }
                            ble_parser.feed_bytes_raw(
                                &notif.value,
                                |_| {},
                                |syx| {
                                    if trace_midi {
                                        eprintln!("[BLE RX SYSEX {}B] {:02x?}", syx.len(), syx);
                                    }
                                    match syx_parser.receive(syx) {
                                        Ok(Some(ev)) => {
                                            if matches!(ev, RxEvent::Packet(_)) {
                                                last_rx_tag.store(
                                                    syx_parser.last_packet_tag,
                                                    Ordering::Relaxed,
                                                );
                                            }
                                            let _ = tx.send(Ok(ev));
                                        }
                                        Ok(None) => {}
                                        Err(e) => {
                                            let _ = tx.send(Err(e));
                                        }
                                    }
                                },
                            );
                        }
                    }
                }
            });

            let force_with_response = Arc::new(AtomicBool::new(
                !midi_char
                    .properties
                    .contains(CharPropFlags::WRITE_WITHOUT_RESPONSE),
            ));
            let last_tx = Arc::new(tokio::sync::Mutex::new(None::<tokio::time::Instant>));
            let (tx_queue_tx, mut tx_queue_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
            let tx_peripheral = peripheral.clone();
            let tx_char = midi_char.clone();
            let tx_last = Arc::clone(&last_tx);
            let tx_fwr = Arc::clone(&force_with_response);
            let tx_worker = tokio::spawn(async move {
                let min_gap = ble_inter_packet_gap(false);
                while let Some(pkt) = tx_queue_rx.recv().await {
                    if is_shutting_down() {
                        break;
                    }
                    let mut guard = tx_last.lock().await;
                    if let Some(prev) = *guard {
                        let elapsed = prev.elapsed();
                        if elapsed < min_gap {
                            tokio::time::sleep(min_gap - elapsed).await;
                        }
                    }
                    let _ = write_ble_with_fallback(
                        &tx_peripheral,
                        &tx_char,
                        &pkt,
                        &tx_fwr,
                        Duration::from_millis(600),
                    )
                    .await;
                    *guard = Some(tokio::time::Instant::now());
                }
            });

            Ok(Self {
                device_name: info.name,
                peripheral,
                midi_char,
                force_with_response,
                last_tx,
                tx_queue: Some(tx_queue_tx),
                shutdown_tx: Some(shutdown_tx),
                _worker: Some(handle),
                _tx_worker: Some(tx_worker),
            })
        })
    }

    /// Queues a BLE-MIDI message onto the background async TX task without blocking the UI thread.
    pub fn send_raw_nonblocking(&self, midi_bytes: &[u8]) -> Result<(), String> {
        if is_shutting_down() {
            return Err("BLE transport shutting down".to_string());
        }
        let Some(tx) = self.tx_queue.as_ref() else {
            return Err("BLE TX queue closed".to_string());
        };
        for pkt in pack_ble_midi_packets(midi_bytes, ble_chunk_size()) {
            tx.send(pkt)
                .map_err(|_| "BLE background TX worker stopped".to_string())?;
        }
        Ok(())
    }

    pub fn send_raw(&self, midi_bytes: &[u8]) -> Result<(), String> {
        if is_shutting_down() {
            return Err("BLE transport shutting down".to_string());
        }
        let rt = ble_runtime()?;
        let pkts = pack_ble_midi_packets(midi_bytes, ble_chunk_size());
        if pkts.is_empty() {
            return Ok(());
        }
        let peripheral = self.peripheral.clone();
        let midi_char = self.midi_char.clone();
        let force_with_response = Arc::clone(&self.force_with_response);
        let last_tx = Arc::clone(&self.last_tx);
        rt.block_on(async move {
            let min_gap = ble_inter_packet_gap(pkts.len() > 1);
            let mut guard = last_tx.lock().await;
            for pkt in &pkts {
                if is_shutting_down() {
                    return Err("BLE transport shutting down".to_string());
                }
                if let Some(prev) = *guard {
                    let elapsed = prev.elapsed();
                    if elapsed < min_gap {
                        tokio::time::sleep(min_gap - elapsed).await;
                    }
                }
                write_ble_with_fallback(
                    &peripheral,
                    &midi_char,
                    pkt,
                    &force_with_response,
                    Duration::from_millis(1200),
                )
                .await?;
                *guard = Some(tokio::time::Instant::now());
            }
            Ok(())
        })
    }
}

impl Drop for BleMidiTransport {
    fn drop(&mut self) {
        // Close TX queue & cancel RX notification task immediately (non-blocking).
        self.tx_queue.take();
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(h) = self._worker.take() {
            h.abort();
        }
        if let Some(h) = self._tx_worker.take() {
            h.abort();
        }
        // NEVER block the AppKit/UI main thread with `rt.block_on(p.disconnect())`!
        // Fire-and-forget bounded disconnect on the background tokio runtime.
        if let Ok(rt) = ble_runtime() {
            let p = self.peripheral.clone();
            rt.spawn(async move {
                let _ = tokio::time::timeout(Duration::from_millis(150), p.disconnect()).await;
            });
        }
    }
}
