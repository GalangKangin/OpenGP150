// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 — Native cross-platform Bluetooth LE MIDI transport (`btleplug`: CoreBluetooth / WinRT / BlueZ).

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::Duration;

use btleplug::api::{Central, Characteristic, Manager as _, Peripheral as _, ScanFilter, WriteType};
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
    std::env::var("OPENGP150_BLE_CHUNK")
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .map(|n| n.clamp(20, 240))
        .unwrap_or(120)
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
    adapter
        .start_scan(ScanFilter::default())
        .await
        .map_err(|e| format!("BLE scan start failed (check Bluetooth permissions): {e}"))?;
    tokio::time::sleep(scan_duration).await;
    let _ = adapter.stop_scan().await;

    let peripherals = adapter
        .peripherals()
        .await
        .map_err(|e| format!("BLE peripheral listing failed: {e}"))?;

    let mut out = Vec::new();
    for p in peripherals {
        let Ok(Some(props)) = p.properties().await else {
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

pub struct BleMidiTransport {
    pub device_name: String,
    peripheral: Peripheral,
    midi_char: Characteristic,
    last_tx: Arc<tokio::sync::Mutex<Option<tokio::time::Instant>>>,
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
    _worker: Option<tokio::task::JoinHandle<()>>,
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

            if !peripheral
                .is_connected()
                .await
                .map_err(|e| format!("BLE state check failed: {e}"))?
            {
                peripheral
                    .connect()
                    .await
                    .map_err(|e| format!("BLE connect to '{}' failed: {e}", info.name))?;
            }
            peripheral
                .discover_services()
                .await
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

            let mut notif_stream = peripheral
                .notifications()
                .await
                .map_err(|e| format!("BLE notification stream failed: {e}"))?;
            peripheral
                .subscribe(&midi_char)
                .await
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
                            let Some(notif) = maybe else { break; };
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

            Ok(Self {
                device_name: info.name,
                peripheral,
                midi_char,
                last_tx: Arc::new(tokio::sync::Mutex::new(None)),
                shutdown_tx: Some(shutdown_tx),
                _worker: Some(handle),
            })
        })
    }

    pub fn send_raw(&self, midi_bytes: &[u8]) -> Result<(), String> {
        let rt = ble_runtime()?;
        let pkts = pack_ble_midi_packets(midi_bytes, ble_chunk_size());
        if pkts.is_empty() {
            return Ok(());
        }
        let peripheral = self.peripheral.clone();
        let midi_char = self.midi_char.clone();
        let last_tx = Arc::clone(&self.last_tx);
        rt.block_on(async move {
            const MIN_GAP: Duration = Duration::from_millis(35);
            let mut guard = last_tx.lock().await;
            for pkt in &pkts {
                if let Some(prev) = *guard {
                    let elapsed = prev.elapsed();
                    if elapsed < MIN_GAP {
                        tokio::time::sleep(MIN_GAP - elapsed).await;
                    }
                }
                peripheral
                    .write(&midi_char, pkt, WriteType::WithoutResponse)
                    .await
                    .map_err(|e| format!("BLE MIDI write failed: {e}"))?;
                *guard = Some(tokio::time::Instant::now());
            }
            Ok(())
        })
    }
}

impl Drop for BleMidiTransport {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Ok(rt) = ble_runtime() {
            let p = self.peripheral.clone();
            let _ = rt.block_on(async move {
                let _ = p.disconnect().await;
            });
        }
    }
}
