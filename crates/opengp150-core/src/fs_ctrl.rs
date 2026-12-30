// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — Shared deterministic footswitch press/hold/combo/tap-tempo state machine
// used by bare-metal firmware (`opengp150-fw`), desktop hardware emulator, and unit tests.

pub const FS_HOLD_MS: u32 = 500;
pub const FS_COMBO_WINDOW_MS: u32 = 75;
pub const FS_COMBO_HOLD_MS: u32 = 600;
pub const TAP_TEMPO_TIMEOUT_MS: u32 = 2500;
pub const MODE_TOAST_MS: u32 = 1000;

/// Bitmasks for `FootswitchCtrl::update`.
pub const FS_BIT_A: u8 = 1 << 0;
pub const FS_BIT_B: u8 = 1 << 1;

/// High-level action emitted by [`FootswitchCtrl::update`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsAction {
    None,
    /// Toggle chromatic tuner on/off (`FS A + FS B` tap).
    TunerToggle,
    /// Toggle tuner output between `Mute (2)` and `Bypass (0)` (`FS A` inside Tuner).
    TunerMuteBypassToggle,
    /// Exit tuner (`FS B` or `A+B` inside Tuner).
    TunerExit,
    /// Cycle quick operational mode (`0=PRESET -> 1=STOMP -> 2=SCENE -> 0`) on `Hold FS B >= 500 ms`.
    CycleQuickMode(u8),
    /// Cycle all 4 modes on Stomp Deck (`Hold FS A + FS B >= 600 ms`).
    CycleAllMode,
    /// Trigger Tap Tempo hit (`Hold FS A >= 500 ms` or subsequent short `FS A` taps while active).
    TapTempoHit,
    /// Returned from Tap Tempo mode after `2.5 s` inactivity.
    TapTempoTimeout,
    /// Toggle Looper screen (`Hold FS A + FS B >= 600 ms` on Home/Looper).
    ToggleLooperPage,
    /// Looper transport action (`0=Rec/Play/Overdub, 1=Stop, 3=Clear`).
    LooperAction(u8),
    /// Toggle Drum machine (`FS A` on Drum screen).
    DrumToggle,
    /// Tap drum tempo (`FS B` on Drum screen).
    DrumTap,
    /// Step preset (`-1` or `+1`).
    StepPreset(i8),
    /// Step scene delta (`1` = next, `3` = prev mod 4).
    StepScene(u8),
    /// Momentary/latching stomp switch press (`0 = FS A, 1 = FS B`).
    StompPress(usize),
    /// Momentary/latching stomp switch release (`0 = FS A, 1 = FS B`).
    StompRelease(usize),
    /// Toggle Hybrid `Preset-First` Stomp/Scene view (`Tap FS B` in `HYBRID_LAYOUT_PRESET_FIRST`).
    HybridStompSceneToggle,
}

/// Active screen context affecting `FS A` / `FS B` gesture bindings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsContext {
    Normal,
    StompDeck,
    Looper,
    Drum,
}

/// Single-core, zero-alloc footswitch gesture engine.
#[derive(Debug, Clone, Copy)]
pub struct FootswitchCtrl {
    prev_mask: u8,
    a_down_ms: Option<u32>,
    b_down_ms: Option<u32>,
    a_hold_fired: bool,
    b_hold_fired: bool,
    combo_ms: Option<u32>,
    combo_hold_fired: bool,
    suppress_release_mask: u8,
    stomp_pressed_mask: u8,
    pub tap_tempo_active: bool,
    tap_tempo_until_ms: u32,
    mode_toast_until_ms: u32,
    pub mode_toast_code: u8,
    looper_b_hold_fired: bool,
}

impl Default for FootswitchCtrl {
    fn default() -> Self {
        Self::new()
    }
}

impl FootswitchCtrl {
    pub const fn new() -> Self {
        Self {
            prev_mask: 0,
            a_down_ms: None,
            b_down_ms: None,
            a_hold_fired: false,
            b_hold_fired: false,
            combo_ms: None,
            combo_hold_fired: false,
            suppress_release_mask: 0,
            stomp_pressed_mask: 0,
            tap_tempo_active: false,
            tap_tempo_until_ms: 0,
            mode_toast_until_ms: 0,
            mode_toast_code: 0,
            looper_b_hold_fired: false,
        }
    }

    #[inline]
    pub fn mode_toast_active(&self, now_ms: u32) -> bool {
        self.mode_toast_until_ms != 0 && self.mode_toast_until_ms.wrapping_sub(now_ms) < 0x8000_0000
    }

    /// Label shown in the 1-second mode banner toast after `Hold FS B` or `Hold FS A+B`.
    pub const fn mode_toast_label(mode: u8) -> &'static [u8] {
        match mode {
            1 => b"MODE: STOMP",
            2 => b"MODE: SCENE",
            3 => b"MODE: HYBRID",
            4 => b"MODE: SETLIST",
            5 => b"MODE: LOOPER",
            10 => b"GAIN APPLIED",
            11 => b"STRUM GUITAR",
            _ => b"MODE: PRESET",
        }
    }

    /// Deterministic `Stomp -> Scene -> Preset -> Looper -> Stomp` step for `FS A+B Hold = Cycle Modes`.
    /// Returns `(next_fs_mode, enter_looper)`.
    #[inline]
    pub const fn next_cycle_all_mode(current_fs_mode: u8, in_looper: bool) -> (u8, bool) {
        if in_looper {
            (1, false) // Looper -> Stomp
        } else {
            match current_fs_mode {
                1 => (2, false), // Stomp -> Scene
                2 => (0, false), // Scene -> Preset
                0 => (0, true),  // Preset -> Looper
                _ => (1, false), // Hybrid / Setlist / other -> Stomp
            }
        }
    }

    /// Returns the next enabled footswitch mode (`0=Preset, 1=Stomp, 2=Scene, 3=Hybrid, 4=Setlist`)
    /// respecting the 5-bit `enabled_mask` (fallback `0x01` if empty so modes are never trapped).
    #[inline]
    pub const fn next_enabled_mode(current: u8, enabled_mask: u8) -> u8 {
        let mask = enabled_mask & crate::DEFAULT_ENABLED_FS_MODES;
        let eff = if mask == 0 { 0x01 } else { mask };
        let start = if current > 4 { 0 } else { current };
        let mut step = 1u8;
        while step <= 5 {
            let cand = (start + step) % 5;
            if (eff & (1u8 << cand)) != 0 {
                return cand;
            }
            step += 1;
        }
        0
    }

    /// Filtered `FS A+B Hold = Cycle Modes` step over enabled modes (`Stomp -> Scene -> Preset -> Hybrid -> Setlist -> Looper -> ...`).
    /// Returns `(next_fs_mode, enter_looper)`.
    #[inline]
    pub const fn next_cycle_all_mode_filtered(
        current: u8,
        in_looper: bool,
        enabled_mask: u8,
    ) -> (u8, bool) {
        const ORDER: [u8; 5] = [1, 2, 0, 3, 4];
        let mask = enabled_mask & crate::DEFAULT_ENABLED_FS_MODES;
        let eff = if mask == 0 { 0x01 } else { mask };
        if in_looper {
            let mut i = 0;
            while i < 5 {
                if (eff & (1u8 << ORDER[i])) != 0 {
                    return (ORDER[i], false);
                }
                i += 1;
            }
            return (0, false);
        }
        let mut pos = 5usize;
        let mut i = 0;
        while i < 5 {
            if ORDER[i] == current {
                pos = i;
                break;
            }
            i += 1;
        }
        let mut j = if pos < 5 { pos + 1 } else { 0 };
        while j < 5 {
            if (eff & (1u8 << ORDER[j])) != 0 {
                return (ORDER[j], false);
            }
            j += 1;
        }
        (if current > 4 { 4 } else { current }, true)
    }

    /// Advances state machine using the default `FS A+B` hold mode (`Direct Looper`),
    /// all 5 modes enabled (`0x1F`), and `Classic` hybrid layout (`0`).
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        sw_mask: u8,
        now_ms: u32,
        ctx: FsContext,
        tuner_enabled: bool,
        fs_mode: u8,
        momentary_mask: u8,
    ) -> FsAction {
        self.update_with_config(
            sw_mask,
            now_ms,
            ctx,
            tuner_enabled,
            fs_mode,
            momentary_mask,
            crate::FS_AB_HOLD_DIRECT_LOOPER,
            0x07, // legacy Preset | Stomp | Scene 3-mode quick cycle
            crate::HYBRID_LAYOUT_CLASSIC,
        )
    }

    /// Advances state machine with configurable `fs_ab_hold_mode` (default mode mask `0x1F`,
    /// `Classic` hybrid layout `0`).
    #[allow(clippy::too_many_arguments)]
    pub fn update_with_hold_mode(
        &mut self,
        sw_mask: u8,
        now_ms: u32,
        ctx: FsContext,
        tuner_enabled: bool,
        fs_mode: u8,
        momentary_mask: u8,
        fs_ab_hold_mode: u8,
    ) -> FsAction {
        self.update_with_config(
            sw_mask,
            now_ms,
            ctx,
            tuner_enabled,
            fs_mode,
            momentary_mask,
            fs_ab_hold_mode,
            0x07, // legacy Preset | Stomp | Scene 3-mode quick cycle
            crate::HYBRID_LAYOUT_CLASSIC,
        )
    }

    /// Full state-machine entry point supporting `fs_ab_hold_mode`, `enabled_fs_modes` (`5-bit`),
    /// and `hybrid_layout` (`0=Classic, 1=Preset-First, 2=Scene+Preset`).
    #[allow(clippy::too_many_arguments)]
    pub fn update_with_config(
        &mut self,
        sw_mask: u8,
        now_ms: u32,
        ctx: FsContext,
        tuner_enabled: bool,
        fs_mode: u8,
        momentary_mask: u8,
        fs_ab_hold_mode: u8,
        enabled_fs_modes: u8,
        hybrid_layout: u8,
    ) -> FsAction {
        let mask = sw_mask & (FS_BIT_A | FS_BIT_B);
        let rising = mask & !self.prev_mask;
        let falling = !mask & self.prev_mask;
        self.prev_mask = mask;

        let mut action = FsAction::None;

        // 1) Expire Tap Tempo mode after 2.5 s of inactivity.
        if self.tap_tempo_active && now_ms.wrapping_sub(self.tap_tempo_until_ms) < 0x8000_0000 {
            self.tap_tempo_active = false;
            action = FsAction::TapTempoTimeout;
        }

        // 2) Tuner mode overrides A/B: [A] Toggle Mute/Bypass, [B] Exit, [A+B] Exit.
        if tuner_enabled {
            self.tap_tempo_active = false;
            self.combo_ms = None;
            self.a_down_ms = None;
            self.b_down_ms = None;
            self.a_hold_fired = false;
            self.b_hold_fired = false;
            if (mask & (FS_BIT_A | FS_BIT_B)) == (FS_BIT_A | FS_BIT_B) && rising != 0 {
                self.suppress_release_mask = FS_BIT_A | FS_BIT_B;
                return FsAction::TunerExit;
            }
            if (rising & FS_BIT_A) != 0 && (mask & FS_BIT_B) == 0 {
                self.suppress_release_mask |= FS_BIT_A;
                return FsAction::TunerMuteBypassToggle;
            }
            if (rising & FS_BIT_B) != 0 && (mask & FS_BIT_A) == 0 {
                self.suppress_release_mask |= FS_BIT_B;
                return FsAction::TunerExit;
            }
            if falling != 0 {
                self.suppress_release_mask &= !falling;
            }
            return FsAction::None;
        }

        // 3) Dual A+B combo detection.
        if (mask & (FS_BIT_A | FS_BIT_B)) == (FS_BIT_A | FS_BIT_B) {
            if self.combo_ms.is_none() {
                self.combo_ms = Some(now_ms);
                self.combo_hold_fired = false;
                self.a_down_ms = None;
                self.b_down_ms = None;
                self.suppress_release_mask |= FS_BIT_A | FS_BIT_B;
            } else if !self.combo_hold_fired
                && self.combo_ms.is_some_and(|t0| now_ms.wrapping_sub(t0) >= FS_COMBO_HOLD_MS)
            {
                self.combo_hold_fired = true;
                action = if fs_ab_hold_mode == crate::FS_AB_HOLD_CYCLE_MODES {
                    FsAction::CycleAllMode
                } else {
                    FsAction::ToggleLooperPage
                };
                return action;
            }
            return action;
        }
        if self.combo_ms.is_some() && (mask & (FS_BIT_A | FS_BIT_B)) != (FS_BIT_A | FS_BIT_B) {
            self.combo_ms = None;
            if !self.combo_hold_fired {
                self.suppress_release_mask |= FS_BIT_A | FS_BIT_B;
                self.tap_tempo_active = false;
                return FsAction::TunerToggle;
            }
            if mask == 0 {
                self.combo_hold_fired = false;
            }
        }
        if mask == 0 {
            self.combo_hold_fired = false;
        }

        // 4) Press edges (rising).
        if (rising & FS_BIT_A) != 0 {
            if self.tap_tempo_active && !matches!(ctx, FsContext::Looper | FsContext::Drum) {
                self.tap_tempo_until_ms = now_ms.wrapping_add(TAP_TEMPO_TIMEOUT_MS);
                self.suppress_release_mask |= FS_BIT_A;
                return FsAction::TapTempoHit;
            }
            if fs_mode == 1 && (momentary_mask & FS_BIT_A) != 0 && !matches!(ctx, FsContext::Looper | FsContext::Drum) {
                self.stomp_pressed_mask |= FS_BIT_A;
                return FsAction::StompPress(0);
            }
            self.a_down_ms = Some(now_ms);
            self.a_hold_fired = false;
        }
        if (rising & FS_BIT_B) != 0 {
            if fs_mode == 1 && (momentary_mask & FS_BIT_B) != 0 && !matches!(ctx, FsContext::Looper | FsContext::Drum) {
                self.stomp_pressed_mask |= FS_BIT_B;
                return FsAction::StompPress(1);
            }
            self.b_down_ms = Some(now_ms);
            self.b_hold_fired = false;
            self.looper_b_hold_fired = false;
        }

        // 5) Hold checks while single switch is down.
        if (mask & FS_BIT_B) != 0 && (mask & FS_BIT_A) == 0 && self.b_down_ms.is_some() {
            let held = now_ms.wrapping_sub(self.b_down_ms.unwrap_or(now_ms));
            if ctx == FsContext::Looper {
                if !self.looper_b_hold_fired && held >= 800 {
                    self.looper_b_hold_fired = true;
                    self.suppress_release_mask |= FS_BIT_B;
                    return FsAction::LooperAction(3); // Clear
                }
            } else if ctx != FsContext::Drum && !self.b_hold_fired && held >= FS_HOLD_MS {
                self.b_hold_fired = true;
                self.suppress_release_mask |= FS_BIT_B;
                if fs_mode == 3 && hybrid_layout == crate::HYBRID_LAYOUT_PRESET_FIRST {
                    self.tap_tempo_active = true;
                    self.tap_tempo_until_ms = now_ms.wrapping_add(TAP_TEMPO_TIMEOUT_MS);
                    return FsAction::TapTempoHit;
                }
                if fs_mode == 3 && hybrid_layout == crate::HYBRID_LAYOUT_SCENE_PRESET {
                    return FsAction::StepPreset(1);
                }
                let next_mode = Self::next_enabled_mode(fs_mode, enabled_fs_modes);
                self.mode_toast_code = next_mode;
                self.mode_toast_until_ms = now_ms.wrapping_add(MODE_TOAST_MS);
                self.tap_tempo_active = false;
                return FsAction::CycleQuickMode(next_mode);
            }
        }

        if (mask & FS_BIT_A) != 0
            && (mask & FS_BIT_B) == 0
            && !matches!(ctx, FsContext::Looper | FsContext::Drum)
            && self.a_down_ms.is_some()
        {
            let held = now_ms.wrapping_sub(self.a_down_ms.unwrap_or(now_ms));
            if !self.a_hold_fired && held >= FS_HOLD_MS {
                self.a_hold_fired = true;
                self.suppress_release_mask |= FS_BIT_A;
                if fs_mode == 3
                    && matches!(
                        hybrid_layout,
                        crate::HYBRID_LAYOUT_PRESET_FIRST | crate::HYBRID_LAYOUT_SCENE_PRESET
                    )
                {
                    return FsAction::StepPreset(-1);
                }
                self.tap_tempo_active = true;
                self.tap_tempo_until_ms = now_ms.wrapping_add(TAP_TEMPO_TIMEOUT_MS);
                return FsAction::TapTempoHit;
            }
        }

        // 6) Release edges (falling).
        if (falling & FS_BIT_A) != 0 {
            let suppressed = (self.suppress_release_mask & FS_BIT_A) != 0;
            self.suppress_release_mask &= !FS_BIT_A;
            let was_momentary = (self.stomp_pressed_mask & FS_BIT_A) != 0;
            self.stomp_pressed_mask &= !FS_BIT_A;
            let had_down = self.a_down_ms.take().is_some();
            self.a_hold_fired = false;
            if was_momentary {
                return FsAction::StompRelease(0);
            }
            if had_down && !suppressed {
                return match ctx {
                    FsContext::Looper => FsAction::LooperAction(0),
                    FsContext::Drum => FsAction::DrumToggle,
                    _ => match fs_mode {
                        1 => FsAction::StompPress(0),
                        2 => FsAction::StepScene(3), // Prev scene (S1..S4)
                        3 => {
                            if hybrid_layout == crate::HYBRID_LAYOUT_SCENE_PRESET {
                                FsAction::StepScene(3)
                            } else {
                                FsAction::StepPreset(1)
                            }
                        }
                        _ => FsAction::StepPreset(-1),
                    },
                };
            }
        }
        if (falling & FS_BIT_B) != 0 {
            let suppressed = (self.suppress_release_mask & FS_BIT_B) != 0;
            self.suppress_release_mask &= !FS_BIT_B;
            let was_momentary = (self.stomp_pressed_mask & FS_BIT_B) != 0;
            self.stomp_pressed_mask &= !FS_BIT_B;
            let had_down = self.b_down_ms.take().is_some();
            self.b_hold_fired = false;
            if was_momentary {
                return FsAction::StompRelease(1);
            }
            if had_down && !suppressed {
                return match ctx {
                    FsContext::Looper => FsAction::LooperAction(1),
                    FsContext::Drum => FsAction::DrumTap,
                    _ => match fs_mode {
                        1 => FsAction::StompPress(1),
                        2 => FsAction::StepScene(1), // Next scene (S1..S4)
                        3 => {
                            if hybrid_layout == crate::HYBRID_LAYOUT_PRESET_FIRST {
                                FsAction::HybridStompSceneToggle
                            } else {
                                FsAction::StepScene(1)
                            }
                        }
                        _ => FsAction::StepPreset(1),
                    },
                };
            }
        }

        action
    }
}
