//! State machine, settings model, and deterministic animation clock for the living cloud mascot.

use bong::db::MascotDbSettings;

use crate::ui::i18n::{AppLanguage, tr};

use super::motion::MascotMotion;

const DEFAULT_PRNG_SEED: u64 = 0x9E37_79B9_7F4A_7C15;
const FULL_POOL_MASK: u8 = 0b1_1111;
const INTRO_DURATION_SECS: f32 = 1.15;
const SWAP_DURATION_SECS: f32 = 0.48;
const BLINK_DURATION_SECS: f32 = 0.16;
const BLINK_MIN_SECS: f32 = 3.0;
const BLINK_MAX_SECS: f32 = 6.0;
const MULTI_CLICK_WINDOW_SECS: f64 = 1.5;
const DECAY_AUTO_RATE_PER_SEC: f32 = 0.04;

/// Deterministic xorshift64 PRNG (avoids pulling in the `rand` crate).
pub fn next_random_u64(state: &mut u64) -> u64 {
    let mut x = if *state == 0 {
        DEFAULT_PRNG_SEED
    } else {
        *state
    };
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

/// Five visual forms of the living cloud mascot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MascotForm {
    #[default]
    Basic,
    SpiritCore,
    Fluffy,
    PartialDecay,
    FullMatrix,
}

impl MascotForm {
    pub const ALL: [Self; 5] = [
        Self::Basic,
        Self::SpiritCore,
        Self::Fluffy,
        Self::PartialDecay,
        Self::FullMatrix,
    ];

    #[inline]
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Basic => 0,
            Self::SpiritCore => 1,
            Self::Fluffy => 2,
            Self::PartialDecay => 3,
            Self::FullMatrix => 4,
        }
    }

    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Basic,
            1 => Self::SpiritCore,
            2 => Self::Fluffy,
            3 => Self::PartialDecay,
            4 => Self::FullMatrix,
            _ => Self::Basic,
        }
    }

    #[inline]
    pub const fn bit(self) -> u8 {
        1u8 << self.to_u8()
    }

    pub fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            Self::Basic => tr(lang, "Cơ bản", "Basic"),
            Self::SpiritCore => tr(lang, "Lõi tinh linh", "Spirit Core"),
            Self::Fluffy => tr(lang, "Bông xốp", "Fluffy"),
            Self::PartialDecay => tr(lang, "Phân rã dần", "Partial Decay"),
            Self::FullMatrix => tr(lang, "Ma trận pixel", "Full Matrix"),
        }
    }
}

/// Dock slot placement for the mascot inside the app shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MascotSlot {
    TopLeft,
    #[default]
    AbovePlaybar,
    Both,
}

impl MascotSlot {
    pub const ALL: [Self; 3] = [Self::TopLeft, Self::AbovePlaybar, Self::Both];

    #[inline]
    pub const fn includes_top_left(self) -> bool {
        matches!(self, Self::TopLeft | Self::Both)
    }

    #[inline]
    pub const fn includes_above_playbar(self) -> bool {
        matches!(self, Self::AbovePlaybar | Self::Both)
    }

    #[inline]
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::TopLeft => 0,
            Self::AbovePlaybar => 1,
            Self::Both => 2,
        }
    }

    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::TopLeft,
            2 => Self::Both,
            _ => Self::AbovePlaybar,
        }
    }

    pub fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            Self::TopLeft => tr(lang, "Góc trên trái", "Top left"),
            Self::AbovePlaybar => tr(lang, "Trên thanh phát", "Above playbar"),
            Self::Both => tr(lang, "Cả hai vị trí", "Both slots"),
        }
    }
}

/// Controls whether the mascot stays on one chosen form or picks from the enabled pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MascotFormMode {
    Fixed,
    #[default]
    PoolRandom,
}

impl MascotFormMode {
    #[inline]
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Fixed => 0,
            Self::PoolRandom => 1,
        }
    }

    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Fixed,
            _ => Self::PoolRandom,
        }
    }

    pub fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            Self::Fixed => tr(lang, "Cố định", "Fixed"),
            Self::PoolRandom => tr(lang, "Ngẫu nhiên từ nhóm", "Pool random"),
        }
    }
}

/// Automatic form swap cadence in `PoolRandom` mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SwapInterval {
    ClickOnly,
    #[default]
    Every1Track,
    Every2Tracks,
}

impl SwapInterval {
    pub const ALL: [Self; 3] = [Self::ClickOnly, Self::Every1Track, Self::Every2Tracks];

    #[inline]
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::ClickOnly => 0,
            Self::Every1Track => 1,
            Self::Every2Tracks => 2,
        }
    }

    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::ClickOnly,
            2 => Self::Every2Tracks,
            _ => Self::Every1Track,
        }
    }

    #[inline]
    pub const fn tracks_threshold(self) -> Option<u32> {
        match self {
            Self::ClickOnly => None,
            Self::Every1Track => Some(1),
            Self::Every2Tracks => Some(2),
        }
    }

    pub fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            Self::ClickOnly => tr(lang, "Chỉ khi bấm", "Click only"),
            Self::Every1Track => tr(lang, "Mỗi bài hát", "Every track"),
            Self::Every2Tracks => tr(lang, "Mỗi 2 bài", "Every 2 tracks"),
        }
    }
}

/// In-memory typed mascot settings synchronized with `MascotDbSettings`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MascotSettings {
    pub enabled: bool,
    pub intro_enabled: bool,
    pub dock_slot: MascotSlot,
    pub form_mode: MascotFormMode,
    pub fixed_form: MascotForm,
    pub pool_mask: u8,
    pub swap_interval: SwapInterval,
    pub decay_override: f32,
    pub dock_scale: f32,
    pub motion_speed: f32,
}

impl Default for MascotSettings {
    fn default() -> Self {
        Self::from(MascotDbSettings::default())
    }
}

impl From<MascotDbSettings> for MascotSettings {
    fn from(raw: MascotDbSettings) -> Self {
        let db = raw.sanitize();
        Self {
            enabled: db.enabled,
            intro_enabled: db.intro_enabled,
            dock_slot: MascotSlot::from_u8(db.dock_slot),
            form_mode: MascotFormMode::from_u8(db.form_mode),
            fixed_form: MascotForm::from_u8(db.fixed_form),
            pool_mask: db.pool_mask,
            swap_interval: SwapInterval::from_u8(db.swap_interval),
            decay_override: db.decay_override,
            dock_scale: db.dock_scale,
            motion_speed: db.motion_speed,
        }
    }
}

impl From<MascotSettings> for MascotDbSettings {
    fn from(s: MascotSettings) -> Self {
        Self {
            enabled: s.enabled,
            intro_enabled: s.intro_enabled,
            dock_slot: s.dock_slot.to_u8(),
            form_mode: s.form_mode.to_u8(),
            fixed_form: s.fixed_form.to_u8(),
            pool_mask: s.effective_pool_mask(),
            swap_interval: s.swap_interval.to_u8(),
            decay_override: s.decay_override,
            dock_scale: s.dock_scale,
            motion_speed: s.motion_speed,
        }
        .sanitize()
    }
}

impl MascotSettings {
    #[inline]
    pub const fn effective_pool_mask(self) -> u8 {
        let masked = self.pool_mask & FULL_POOL_MASK;
        if masked == 0 { FULL_POOL_MASK } else { masked }
    }

    #[inline]
    pub const fn pool_contains(self, form: MascotForm) -> bool {
        (self.effective_pool_mask() & form.bit()) != 0
    }

    /// Toggles `form` inside the random pool while keeping at least one form enabled.
    pub fn toggle_pool_form(&mut self, form: MascotForm) -> bool {
        let mask = self.effective_pool_mask();
        let bit = form.bit();
        if (mask & bit) != 0 {
            if mask.count_ones() <= 1 {
                self.pool_mask = mask;
                return false;
            }
            self.pool_mask = mask & !bit;
        } else {
            self.pool_mask = mask | bit;
        }
        true
    }
}

/// Active lifecycle animation phase of the mascot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MascotLifecycle {
    IntroHop {
        progress: f32,
    },
    PlayingBob,
    IdleResting,
    ProgressiveDecay,
    ShatterSwap {
        progress: f32,
        outgoing: MascotForm,
        incoming: MascotForm,
        dir: f32,
    },
}

/// Current eye expression rendered on the mascot face.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EyeExpression {
    Normal,
    Wink { remaining: f32 },
    Happy { remaining: f32 },
    Dizzy { remaining: f32 },
    Sleepy,
}

/// Per-frame external context supplied to `MascotEngine::step`.
#[derive(Debug, Clone, Copy, Default)]
pub struct MascotFrameContext {
    pub is_playing: bool,
    pub window_hidden: bool,
    pub track_progress: f32,
    pub pointer_offset: Option<egui::Vec2>,
    pub dt: f32,
}

/// Stateful mascot simulation engine with strict 0 Hz idle settle behavior.
#[derive(Debug, Clone)]
pub struct MascotEngine {
    pub settings: MascotSettings,
    pub active_form: MascotForm,
    pub lifecycle: MascotLifecycle,
    pub eye_expression: EyeExpression,
    pub decay_progress: f32,
    pub decay_manual_override: bool,
    pub motion: MascotMotion,
    pub settings_dirty: bool,
    tracks_since_swap: u32,
    recent_clicks: Vec<f64>,
    prng_state: u64,
    blink_timer: f32,
    blink_phase: f32,
    swap_dir_sign: f32,
    last_needs_repaint: bool,
}

impl Default for MascotEngine {
    fn default() -> Self {
        Self {
            settings: MascotSettings::default(),
            active_form: MascotForm::Basic,
            lifecycle: MascotLifecycle::IdleResting,
            eye_expression: EyeExpression::Sleepy,
            decay_progress: 0.35,
            decay_manual_override: false,
            motion: MascotMotion::new_settled(),
            settings_dirty: false,
            tracks_since_swap: 0,
            recent_clicks: Vec::new(),
            prng_state: DEFAULT_PRNG_SEED,
            blink_timer: 4.2,
            blink_phase: 0.0,
            swap_dir_sign: 1.0,
            last_needs_repaint: false,
        }
    }
}

impl MascotEngine {
    /// Applies database settings and optionally kicks off the startup intro hop.
    pub fn apply_db_settings(&mut self, db: MascotDbSettings, trigger_startup_intro: bool) {
        self.settings = MascotSettings::from(db);
        match self.settings.form_mode {
            MascotFormMode::Fixed => {
                self.active_form = self.settings.fixed_form;
            }
            MascotFormMode::PoolRandom => {
                if !self.settings.pool_contains(self.active_form) {
                    let mask = self.settings.effective_pool_mask();
                    if let Some(first) = MascotForm::ALL.into_iter().find(|f| (mask & f.bit()) != 0)
                    {
                        self.active_form = first;
                    }
                }
            }
        }
        self.decay_progress = self.settings.decay_override.clamp(0.0, 1.0);
        self.decay_manual_override = false;
        self.settings_dirty = false;

        if trigger_startup_intro && self.settings.enabled && self.settings.intro_enabled {
            self.trigger_intro();
        } else {
            self.lifecycle = MascotLifecycle::IdleResting;
            self.eye_expression = EyeExpression::Sleepy;
            self.motion = MascotMotion::new_settled();
            self.blink_phase = 0.0;
            self.last_needs_repaint = false;
        }
    }

    /// Consumes and returns whether in-memory mascot settings need persisting to SQLite.
    pub fn take_settings_dirty(&mut self) -> bool {
        let dirty = self.settings_dirty;
        self.settings_dirty = false;
        dirty
    }

    /// Reports whether the previous `step` call requires another animation frame.
    #[inline]
    pub const fn needs_repaint(&self) -> bool {
        self.last_needs_repaint
    }

    /// Returns `true` only for discrete transitions (`IntroHop`, `ShatterSwap`) or unsettled
    /// resting reactions, keeping steady playback bob/patrol out of `has_active_animation()`.
    #[inline]
    pub const fn is_transitioning(&self) -> bool {
        if !self.settings.enabled {
            return false;
        }
        matches!(
            self.lifecycle,
            MascotLifecycle::IntroHop { .. } | MascotLifecycle::ShatterSwap { .. }
        ) || (matches!(self.lifecycle, MascotLifecycle::IdleResting) && self.last_needs_repaint)
    }

    /// Eye openness scalar in `[0.0, 1.0]` (`1.0` open, `0.0` closed at blink midpoint).
    #[inline]
    pub const fn blink_openness(&self) -> f32 {
        if self.blink_phase <= 0.0 || self.blink_phase >= 1.0 {
            return 1.0;
        }
        let tri = if self.blink_phase < 0.5 {
            1.0 - 2.0 * self.blink_phase
        } else {
            2.0 * self.blink_phase - 1.0
        };
        tri * tri
    }

    /// Enables or disables the mascot, settling immediately at 0 Hz when turned off.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.settings.enabled = enabled;
        self.settings_dirty = true;
        if !enabled {
            self.lifecycle = MascotLifecycle::IdleResting;
            self.eye_expression = EyeExpression::Sleepy;
            self.motion = MascotMotion::new_settled();
            self.blink_phase = 0.0;
            self.recent_clicks.clear();
            self.last_needs_repaint = false;
        } else {
            self.last_needs_repaint = true;
        }
    }

    /// Starts the center-screen intro hop into the active dock slot.
    pub fn trigger_intro(&mut self) {
        if !self.settings.enabled {
            return;
        }
        self.lifecycle = MascotLifecycle::IntroHop { progress: 0.0 };
        self.eye_expression = EyeExpression::Normal;
        self.blink_phase = 0.0;
        self.motion.impulse_hop(0.8);
        self.last_needs_repaint = true;
    }

    /// Swaps into the `PartialDecay` form with a shatter transition.
    pub fn trigger_decay_swap(&mut self) {
        if !self.settings.enabled {
            return;
        }
        self.start_swap(MascotForm::PartialDecay);
    }

    /// Swaps to a random distinct form from the enabled pool.
    pub fn trigger_random_form(&mut self) {
        if !self.settings.enabled {
            return;
        }
        let incoming = self.pick_next_pool_form(false);
        if incoming != self.active_form {
            self.start_swap(incoming);
        }
    }

    /// Switches settings to `Fixed` mode on `form` and transitions to it immediately.
    pub fn set_fixed_form(&mut self, form: MascotForm) {
        self.settings.form_mode = MascotFormMode::Fixed;
        self.settings.fixed_form = form;
        self.settings_dirty = true;
        if !self.settings.enabled {
            self.active_form = form;
            if form == MascotForm::PartialDecay {
                self.decay_progress = self.settings.decay_override.clamp(0.0, 1.0);
            }
            self.last_needs_repaint = false;
            return;
        }
        if self.active_form != form {
            self.start_swap(form);
        }
    }

    /// Sets manual decay override for previewing or pinning `PartialDecay` progress.
    pub fn set_decay_override(&mut self, val: f32) {
        let clamped = if val.is_finite() {
            val.clamp(0.0, 1.0)
        } else {
            0.35
        };
        self.settings.decay_override = clamped;
        self.decay_progress = clamped;
        self.decay_manual_override = true;
        self.settings_dirty = true;
        self.last_needs_repaint = self.settings.enabled;
    }

    /// Handles track transitions for automatic `PoolRandom` swapping.
    pub fn on_track_changed(&mut self) {
        if !self.settings.enabled || self.settings.form_mode != MascotFormMode::PoolRandom {
            return;
        }
        let Some(threshold) = self.settings.swap_interval.tracks_threshold() else {
            return;
        };
        self.tracks_since_swap = self.tracks_since_swap.saturating_add(1);
        if self.tracks_since_swap >= threshold {
            self.tracks_since_swap = 0;
            self.trigger_random_form();
        }
    }

    /// Plays a brief wink and joyful hop when the user likes a track.
    pub fn on_track_liked(&mut self) {
        if !self.settings.enabled {
            return;
        }
        self.eye_expression = EyeExpression::Wink { remaining: 1.1 };
        self.motion.impulse_hop(1.1);
        self.last_needs_repaint = true;
    }

    /// Handles a mascot click: tracks rapid-click dizzy reaction and triggers a form swap.
    pub fn on_clicked(&mut self, now_secs: f64) {
        if !self.settings.enabled {
            return;
        }
        if now_secs.is_finite() {
            self.recent_clicks
                .retain(|&t| t <= now_secs && now_secs - t <= MULTI_CLICK_WINDOW_SECS);
            self.recent_clicks.push(now_secs);
        } else {
            self.recent_clicks.clear();
        }

        if self.recent_clicks.len() >= 4 {
            self.eye_expression = EyeExpression::Dizzy { remaining: 2.2 };
            self.motion.impulse_bounce(1.65);
        } else {
            self.eye_expression = EyeExpression::Happy { remaining: 0.9 };
            self.motion.impulse_bounce(1.0);
        }

        // Commit the visually dominant incoming form before reacting to mid-swap clicks.
        if let MascotLifecycle::ShatterSwap {
            progress, incoming, ..
        } = self.lifecycle
        {
            if progress >= 0.34 {
                self.active_form = incoming;
            }
        }

        let incoming = if self.active_form == MascotForm::PartialDecay {
            MascotForm::FullMatrix
        } else {
            self.pick_next_pool_form(true)
        };
        self.start_swap(incoming);
    }

    /// Advances mascot lifecycle, springs, blink, and expression timers.
    /// Returns `true` when another frame repaint is required, `false` at 0 Hz idle.
    pub fn step(&mut self, ctx: MascotFrameContext) -> bool {
        if !self.settings.enabled || ctx.window_hidden {
            self.last_needs_repaint = false;
            return false;
        }

        let dt = if ctx.dt.is_finite() {
            ctx.dt.clamp(0.0, 0.05)
        } else {
            0.0
        };
        let speed = if self.settings.motion_speed.is_finite() {
            self.settings.motion_speed.clamp(0.4, 2.0)
        } else {
            1.0
        };

        let expr_active = self.step_expression(dt);
        let needs_repaint;

        match self.lifecycle {
            MascotLifecycle::IntroHop { progress } => {
                let next = (progress + dt * speed / INTRO_DURATION_SECS).clamp(0.0, 1.0);
                if ctx.is_playing {
                    self.motion.step_playing(dt, speed, ctx.pointer_offset);
                } else {
                    let _ = self.motion.step_resting(dt);
                }
                if next >= 1.0 {
                    self.lifecycle = Self::steady_lifecycle(ctx.is_playing, self.active_form);
                    self.motion.impulse_bounce(0.65);
                } else {
                    self.lifecycle = MascotLifecycle::IntroHop { progress: next };
                }
                needs_repaint = true;
            }
            MascotLifecycle::ShatterSwap {
                progress,
                outgoing,
                incoming,
                dir,
            } => {
                let next = (progress + dt * speed / SWAP_DURATION_SECS).clamp(0.0, 1.0);
                if ctx.is_playing {
                    self.motion.step_playing(dt, speed, ctx.pointer_offset);
                } else {
                    let _ = self.motion.step_resting(dt);
                }
                if next >= 1.0 {
                    self.active_form = incoming;
                    if incoming == MascotForm::PartialDecay {
                        self.decay_progress = self.settings.decay_override.clamp(0.0, 1.0);
                    }
                    self.decay_manual_override = false;
                    self.lifecycle = Self::steady_lifecycle(ctx.is_playing, self.active_form);
                    self.motion.impulse_bounce(0.5);
                } else {
                    self.lifecycle = MascotLifecycle::ShatterSwap {
                        progress: next,
                        outgoing,
                        incoming,
                        dir,
                    };
                }
                needs_repaint = true;
            }
            MascotLifecycle::PlayingBob => {
                if !ctx.is_playing {
                    self.lifecycle = MascotLifecycle::IdleResting;
                    let motion_active = self.motion.step_resting(dt);
                    if !expr_active {
                        self.eye_expression = EyeExpression::Sleepy;
                    }
                    needs_repaint = motion_active || expr_active;
                } else if self.active_form == MascotForm::PartialDecay {
                    self.lifecycle = MascotLifecycle::ProgressiveDecay;
                    self.motion.step_playing(dt, speed, ctx.pointer_offset);
                    needs_repaint = true;
                } else {
                    if matches!(self.eye_expression, EyeExpression::Sleepy) {
                        self.eye_expression = EyeExpression::Normal;
                    }
                    self.motion.step_playing(dt, speed, ctx.pointer_offset);
                    needs_repaint = true;
                }
            }
            MascotLifecycle::ProgressiveDecay => {
                if !ctx.is_playing {
                    self.lifecycle = MascotLifecycle::IdleResting;
                    let motion_active = self.motion.step_resting(dt);
                    if !expr_active {
                        self.eye_expression = EyeExpression::Sleepy;
                    }
                    needs_repaint = motion_active || expr_active;
                } else if self.active_form != MascotForm::PartialDecay {
                    self.lifecycle = MascotLifecycle::PlayingBob;
                    self.motion.step_playing(dt, speed, ctx.pointer_offset);
                    needs_repaint = true;
                } else {
                    if matches!(self.eye_expression, EyeExpression::Sleepy) {
                        self.eye_expression = EyeExpression::Normal;
                    }
                    self.motion.step_playing(dt, speed, ctx.pointer_offset);
                    if !self.decay_manual_override {
                        let target = if ctx.track_progress.is_finite() {
                            ctx.track_progress.clamp(0.0, 1.0)
                        } else {
                            self.decay_progress
                        };
                        let progressed = self.decay_progress.max(target) + dt * speed * DECAY_AUTO_RATE_PER_SEC;
                        self.decay_progress = progressed.clamp(0.0, 1.0);
                        if self.decay_progress >= 1.0 {
                            self.start_swap(MascotForm::FullMatrix);
                        }
                    }
                    needs_repaint = true;
                }
            }
            MascotLifecycle::IdleResting => {
                if ctx.is_playing {
                    self.lifecycle = Self::steady_lifecycle(true, self.active_form);
                    if matches!(self.eye_expression, EyeExpression::Sleepy) {
                        self.eye_expression = EyeExpression::Normal;
                    }
                    self.motion.step_playing(dt, speed, ctx.pointer_offset);
                    needs_repaint = true;
                } else {
                    let motion_active = self.motion.step_resting(dt);
                    if !expr_active {
                        self.eye_expression = EyeExpression::Sleepy;
                    }
                    needs_repaint = motion_active || expr_active;
                }
            }
        }

        if needs_repaint {
            self.step_blink(dt);
        } else {
            self.blink_phase = 0.0;
        }

        self.last_needs_repaint = needs_repaint;
        needs_repaint
    }

    #[inline]
    fn steady_lifecycle(is_playing: bool, form: MascotForm) -> MascotLifecycle {
        if !is_playing {
            MascotLifecycle::IdleResting
        } else if form == MascotForm::PartialDecay {
            MascotLifecycle::ProgressiveDecay
        } else {
            MascotLifecycle::PlayingBob
        }
    }

    fn start_swap(&mut self, incoming: MascotForm) {
        if let MascotLifecycle::ShatterSwap {
            progress,
            incoming: prev_in,
            ..
        } = self.lifecycle
        {
            if progress >= 0.34 {
                self.active_form = prev_in;
            }
        }
        let dir = self.swap_dir_sign;
        self.swap_dir_sign = -self.swap_dir_sign;
        self.lifecycle = MascotLifecycle::ShatterSwap {
            progress: 0.0,
            outgoing: self.active_form,
            incoming,
            dir,
        };
        self.last_needs_repaint = true;
    }

    fn pick_next_pool_form(&mut self, allow_all_fallback: bool) -> MascotForm {
        let mask = self.settings.effective_pool_mask();
        let mut candidates = [MascotForm::Basic; 5];
        let mut count = 0usize;
        for form in MascotForm::ALL {
            if (mask & form.bit()) != 0 && form != self.active_form {
                candidates[count] = form;
                count += 1;
            }
        }
        if count > 0 {
            let idx = (next_random_u64(&mut self.prng_state) as usize) % count;
            return candidates[idx];
        }
        if allow_all_fallback {
            let next_idx = ((self.active_form.to_u8() as usize) + 1) % MascotForm::ALL.len();
            MascotForm::ALL[next_idx]
        } else {
            self.active_form
        }
    }

    fn step_expression(&mut self, dt: f32) -> bool {
        match self.eye_expression {
            EyeExpression::Wink { remaining } => {
                let next = remaining - dt;
                if next <= 0.0 {
                    self.eye_expression = EyeExpression::Normal;
                    false
                } else {
                    self.eye_expression = EyeExpression::Wink { remaining: next };
                    true
                }
            }
            EyeExpression::Happy { remaining } => {
                let next = remaining - dt;
                if next <= 0.0 {
                    self.eye_expression = EyeExpression::Normal;
                    false
                } else {
                    self.eye_expression = EyeExpression::Happy { remaining: next };
                    true
                }
            }
            EyeExpression::Dizzy { remaining } => {
                let next = remaining - dt;
                if next <= 0.0 {
                    self.eye_expression = EyeExpression::Normal;
                    false
                } else {
                    self.eye_expression = EyeExpression::Dizzy { remaining: next };
                    true
                }
            }
            EyeExpression::Normal | EyeExpression::Sleepy => false,
        }
    }

    fn step_blink(&mut self, dt: f32) {
        if matches!(
            self.eye_expression,
            EyeExpression::Sleepy | EyeExpression::Dizzy { .. } | EyeExpression::Wink { .. }
        ) {
            self.blink_phase = 0.0;
            return;
        }
        if self.blink_phase > 0.0 {
            let next = self.blink_phase + dt / BLINK_DURATION_SECS;
            if next >= 1.0 {
                self.blink_phase = 0.0;
                let frac = (next_random_u64(&mut self.prng_state) % 10_000) as f32 / 10_000.0;
                self.blink_timer = BLINK_MIN_SECS + frac * (BLINK_MAX_SECS - BLINK_MIN_SECS);
            } else {
                self.blink_phase = next;
            }
        } else {
            self.blink_timer -= dt;
            if self.blink_timer <= 0.0 {
                self.blink_phase = 0.001;
            }
        }
    }
}
