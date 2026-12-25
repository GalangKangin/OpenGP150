// SPDX-License-Identifier: GPL-3.0-only
//! External USB MIDI DSP host protocol. See docs/EXTERNAL_HOST.md for the wire interface.

const PREFIX: [u8; 5] = [0xf0, 0x7d, b'O', b'G', b'H'];
const VERSION: u8 = 1;
const STATUS: u8 = 1;
const ENTRY: u8 = 2;
const LOAD: u8 = 3;
const SET: u8 = 4;
const REPLY: u8 = 0x40;
const POLL_MS: u32 = 500;
const TIMEOUT_MS: u32 = 1_000;
const LOAD_TIMEOUT_MS: u32 = 7_000;
const MODEL_LEN: usize = 20;
const LABEL_LEN: usize = 7;
pub const CONTROL_COUNT: usize = 5;

pub fn owns_frame(bytes: &[u8]) -> bool {
    bytes.starts_with(&PREFIX)
}

pub struct Request {
    bytes: [u8; 14],
    len: usize,
}

impl Request {
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    fn new(command: u8, seq: u16, body: &[u8]) -> Self {
        let mut bytes = [0; 14];
        bytes[..5].copy_from_slice(&PREFIX);
        bytes[5..9].copy_from_slice(&[VERSION, command, (seq & 127) as u8, (seq >> 7) as u8]);
        let end = 9 + body.len();
        bytes[9..end].copy_from_slice(body);
        bytes[end] = 0xf7;
        Self { bytes, len: end + 1 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Control {
    pub label: [u8; LABEL_LEN],
    pub value: u8,
}

impl Control {
    const EMPTY: Self = Self {
        label: [b' '; LABEL_LEN],
        value: 127,
    };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct HostView {
    pub online: bool,
    pub model_count: u16,
    pub cursor: u16,
    pub selected: [u8; MODEL_LEN],
    pub active: [u8; MODEL_LEN],
    pub controls: [Control; CONTROL_COUNT],
    pub load_pct: u8,
    pub notice: Notice,
}

impl HostView {
    /// Row zero is Model. Keep control indices stable even when some rows are hidden.
    pub fn panel_row(&self, current: u8, direction: i8) -> u8 {
        let mut row = current;
        for _ in 0..=CONTROL_COUNT {
            row = (i16::from(row) + i16::from(direction.signum())).rem_euclid(CONTROL_COUNT as i16 + 1) as u8;
            if row == 0 || self.controls[usize::from(row - 1)].value <= 100 {
                return row;
            }
            if direction == 0 {
                return 0;
            }
        }
        0
    }

    pub const EMPTY: Self = Self {
        online: false,
        model_count: 0,
        cursor: 0,
        selected: [b' '; MODEL_LEN],
        active: [b' '; MODEL_LEN],
        controls: [Control::EMPTY; CONTROL_COUNT],
        load_pct: 127,
        notice: Notice::None,
    };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Notice {
    None,
    Loading,
    LoadFailed,
    LoadUnconfirmed,
    ControlFailed,
}

#[derive(Clone, Copy)]
struct Pending {
    command: u8,
    sent_at: u32,
    entry: u16,
}

pub struct HostSession {
    view: HostView,
    next_seq: u16,
    pending: Option<Pending>,
    last_status: Option<u32>,
    catalog: u32,
    selected_id: u32,
    load: u32,
    edits: [u8; CONTROL_COUNT],
}

impl HostSession {
    pub const fn new() -> Self {
        Self {
            view: HostView::EMPTY,
            next_seq: 0,
            pending: None,
            last_status: None,
            catalog: 0,
            selected_id: 0,
            load: 0,
            edits: [127; CONTROL_COUNT],
        }
    }

    pub fn view(&self) -> HostView {
        self.view
    }

    pub fn browse(&mut self, step: i32) {
        if self.view.model_count == 0 || self.view.notice == Notice::Loading {
            return;
        }
        let next = (i32::from(self.view.cursor) + step.clamp(-16383, 16383)).rem_euclid(i32::from(self.view.model_count)) as u16;
        if next != self.view.cursor {
            self.view.cursor = next;
            self.view.selected.fill(b' ');
            self.selected_id = 0;
            self.view.notice = Notice::None;
        }
    }

    pub fn load_selected(&mut self) {
        if self.selected_id != 0 && self.view.notice != Notice::Loading {
            self.load = self.selected_id;
            self.view.notice = Notice::Loading;
        }
    }

    pub fn tweak(&mut self, index: usize, delta: i32) {
        if self.view.notice == Notice::Loading {
            return;
        }
        if let Some(ctrl) = self.view.controls.get_mut(index)
            && ctrl.value <= 100
        {
            ctrl.value = (i32::from(ctrl.value) + delta.clamp(-100, 100)).clamp(0, 100) as u8;
            self.edits[index] = ctrl.value;
            self.view.notice = Notice::None;
        }
    }

    /// Generates at most one frame; operations serialize so replies can never update the wrong control or model.
    pub fn poll(&mut self, now: u32, enabled: bool) -> Option<Request> {
        if !enabled {
            self.disconnect();
            return None;
        }
        if let Some(pending) = self.pending {
            if now.wrapping_sub(pending.sent_at) < pending.timeout() {
                return None;
            }
            self.pending = None;
            match pending.command {
                LOAD => self.view.notice = Notice::LoadUnconfirmed,
                SET => self.view.notice = Notice::ControlFailed,
                _ => self.disconnect(),
            }
            self.last_status = None;
        }
        let mut body = [0; 4];
        let (command, len) = if self.load != 0 {
            for (shift, byte) in body.iter_mut().enumerate() {
                *byte = ((self.load >> (shift * 7)) & 127) as u8;
            }
            self.load = 0;
            (LOAD, 4)
        } else if self.last_status.is_none_or(|at| now.wrapping_sub(at) >= POLL_MS) {
            (STATUS, 0)
        } else if let Some(index) = self.edits.iter().position(|&value| value <= 100) {
            body[..2].copy_from_slice(&[index as u8, self.edits[index]]);
            self.edits[index] = 127;
            (SET, 2)
        } else if self.selected_id == 0 && self.view.model_count != 0 {
            body[..2].copy_from_slice(&[(self.view.cursor & 127) as u8, (self.view.cursor >> 7) as u8]);
            (ENTRY, 2)
        } else {
            return None;
        };
        self.next_seq = (self.next_seq + 1) & 0x3fff;
        self.pending = Some(Pending {
            command,
            sent_at: now,
            entry: self.view.cursor,
        });
        Some(Request::new(command, self.next_seq, &body[..len]))
    }

    /// Ignores foreign, stale, malformed or unsupported messages without disturbing the outstanding transaction.
    pub fn receive(&mut self, bytes: &[u8], now: u32) {
        let Some(pending) = self.pending else { return };
        if !(10..=80).contains(&bytes.len())
            || !owns_frame(bytes)
            || bytes[5] != VERSION
            || bytes[6] != (REPLY | pending.command)
            || bytes.last() != Some(&0xf7)
            || bytes[5..bytes.len() - 1].iter().any(|&b| b > 127)
            || self.next_seq != read14(&bytes[7..9])
            || now.wrapping_sub(pending.sent_at) >= pending.timeout()
        {
            return;
        }
        let body = &bytes[9..bytes.len() - 1];
        match pending.command {
            STATUS if body.len() == 7 + MODEL_LEN + CONTROL_COUNT * (LABEL_LEN + 1) => {
                let count = read14(body);
                let catalog = read28(&body[3..7]);
                if self.view.model_count != count || self.catalog != catalog {
                    self.catalog = catalog;
                    self.view.cursor = self.view.cursor.min(count.saturating_sub(1));
                    self.selected_id = 0;
                    self.view.selected.fill(b' ');
                }
                self.view.model_count = count;
                self.view.load_pct = if body[2] <= 100 { body[2] } else { 127 };
                copy_label(&mut self.view.active, &body[7..7 + MODEL_LEN]);
                for (i, row) in body[7 + MODEL_LEN..].chunks_exact(LABEL_LEN + 1).enumerate() {
                    copy_label(&mut self.view.controls[i].label, &row[..LABEL_LEN]);
                    let value = row[LABEL_LEN];
                    self.view.controls[i].value = if value > 100 {
                        self.edits[i] = 127;
                        127
                    } else if self.edits[i] <= 100 {
                        self.edits[i]
                    } else {
                        value
                    };
                }
                self.view.online = true;
                self.last_status = Some(now);
            }
            ENTRY if body.len() == 6 + MODEL_LEN && read14(body) == pending.entry => {
                if pending.entry == self.view.cursor {
                    self.selected_id = read28(&body[2..6]);
                    copy_label(&mut self.view.selected, &body[6..]);
                }
            }
            LOAD if matches!(body, [0..=2]) => {
                self.view.notice = match body[0] {
                    0 => Notice::None,
                    1 => Notice::LoadFailed,
                    _ => Notice::LoadUnconfirmed,
                };
                self.last_status = None;
                self.catalog = 0;
            }
            SET if matches!(body, [0..=1]) => {
                if body[0] != 0 {
                    self.view.notice = Notice::ControlFailed;
                }
                self.last_status = None;
            }
            _ => return,
        }
        self.pending = None;
    }

    fn disconnect(&mut self) {
        self.view = HostView::EMPTY;
        self.pending = None;
        self.last_status = None;
        self.selected_id = 0;
        self.load = 0;
        self.edits = [127; CONTROL_COUNT];
    }
}

impl Pending {
    fn timeout(self) -> u32 {
        if self.command == LOAD { LOAD_TIMEOUT_MS } else { TIMEOUT_MS }
    }
}

fn read14(bytes: &[u8]) -> u16 {
    u16::from(bytes[0]) | (u16::from(bytes[1]) << 7)
}

fn read28(bytes: &[u8]) -> u32 {
    bytes.iter().rev().fold(0, |id, &b| (id << 7) | u32::from(b))
}

fn copy_label<const N: usize>(dest: &mut [u8; N], bytes: &[u8]) {
    for (out, &byte) in dest.iter_mut().zip(bytes) {
        *out = if (32..=126).contains(&byte) { byte } else { b' ' };
    }
}
