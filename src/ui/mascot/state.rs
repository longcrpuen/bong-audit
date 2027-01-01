//! State machine, 2-group 9-form model, orthogonal code effects, context-aware
//! perch anchors, and strict 0 Hz idle settle behavior for Bông Pet.

use bong::db::MascotDbSettings;
use egui::{Pos2, Rect};

use crate::ui::i18n::{AppLanguage, tr};

use super::motion::MascotMotion;
use super::sprites::MascotSpriteId;

const DEFAULT_PRNG_SEED: u64 = 0x9E37_79B9_7F4A_7C15;
const FULL_POOL_MASK: u16 = 0x01FF; // 9 base forms
const INTRO_DURATION_SECS: f32 = 1.05;
const SWAP_DURATION_SECS: f32 = 0.48;
const HOP_DURATION_SECS: f32 = 0.52;
const EKKO_DASH_DURATION_SECS: f32 = 0.34;
const MELT_ANIM_DURATION_SECS: f32 = 0.80;
const MULTI_CLICK_WINDOW_SECS: f64 = 1.5;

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

/// The 9 concrete cloud body forms across 2 groups (4 Basic + 5 Material).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum MascotBaseForm {
    // Group 1 — Basic (with Layer 0 separated floating celestial orb)
    BasicMorning = 0,
    #[default]
    BasicNoon = 1,
    BasicEvening = 2,
    BasicNight = 3,
    // Group 2 — Material (5 textured 3D cloud bodies)
    SpiritCore = 4,
    Fluffy = 5,
    QuicksandGlow = 6,
    Frosted = 7,
    Titanium = 8,
}

impl MascotBaseForm {
    pub const ALL: [Self; 9] = [
        Self::BasicMorning,
        Self::BasicNoon,
        Self::BasicEvening,
        Self::BasicNight,
        Self::SpiritCore,
        Self::Fluffy,
        Self::QuicksandGlow,
        Self::Frosted,
        Self::Titanium,
    ];

    pub const BASIC_ALL: [Self; 4] = [
        Self::BasicMorning,
        Self::BasicNoon,
        Self::BasicEvening,
        Self::BasicNight,
    ];

    pub const MATERIAL_ALL: [Self; 5] = [
        Self::SpiritCore,
        Self::Fluffy,
        Self::QuicksandGlow,
        Self::Frosted,
        Self::Titanium,
    ];

    /// Resolves local hour (`0..=23`) to the Basic time-of-day cloud form:
    /// Morning `5..10`, Noon `10..16`, Evening `16..19`, Night `19..24 | 0..5`.
    #[inline]
    pub const fn resolve_basic_for_hour(hour: u8) -> Self {
        match hour {
            5..10 => Self::BasicMorning,
            10..16 => Self::BasicNoon,
            16..19 => Self::BasicEvening,
            _ => Self::BasicNight,
        }
    }

    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }

    #[inline]
    pub const fn bit(self) -> u16 {
        1u16 << (self as u8)
    }

    #[inline]
    pub const fn is_basic(self) -> bool {
        matches!(
            self,
            Self::BasicMorning | Self::BasicNoon | Self::BasicEvening | Self::BasicNight
        )
    }

    /// Returns `true` for dark cloud bodies requiring luminous pale eye ink.
    #[inline]
    pub const fn is_dark_body(self) -> bool {
        matches!(self, Self::BasicNight | Self::SpiritCore | Self::Titanium)
    }

    #[inline]
    pub const fn sprite_id(self) -> MascotSpriteId {
        match self {
            Self::BasicMorning => MascotSpriteId::BasicMorning,
            Self::BasicNoon => MascotSpriteId::BasicNoon,
            Self::BasicEvening => MascotSpriteId::BasicEvening,
            Self::BasicNight => MascotSpriteId::BasicNight,
            Self::SpiritCore => MascotSpriteId::SpiritCore,
            Self::Fluffy => MascotSpriteId::Fluffy,
            Self::QuicksandGlow => MascotSpriteId::QuicksandGlow,
            Self::Frosted => MascotSpriteId::Frosted,
            Self::Titanium => MascotSpriteId::Titanium,
        }
    }

    #[inline]
    pub const fn celestial_sprite_id(self) -> Option<MascotSpriteId> {
        match self {
            Self::BasicMorning => Some(MascotSpriteId::CelestialMorning),
            Self::BasicNoon => Some(MascotSpriteId::CelestialNoon),
            Self::BasicEvening => Some(MascotSpriteId::CelestialEvening),
            Self::BasicNight => Some(MascotSpriteId::CelestialNight),
            _ => None,
        }
    }

    #[inline]
    pub const fn to_form_choice(self) -> MascotForm {
        match self {
            Self::BasicMorning => MascotForm::BasicMorning,
            Self::BasicNoon => MascotForm::BasicNoon,
            Self::BasicEvening => MascotForm::BasicEvening,
            Self::BasicNight => MascotForm::BasicNight,
            Self::SpiritCore => MascotForm::SpiritCore,
            Self::Fluffy => MascotForm::Fluffy,
            Self::QuicksandGlow => MascotForm::QuicksandGlow,
            Self::Frosted => MascotForm::Frosted,
            Self::Titanium => MascotForm::Titanium,
        }
    }

    pub fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            Self::BasicMorning => tr(lang, "Bình minh", "Morning"),
            Self::BasicNoon => tr(lang, "Ban trưa", "Noon"),
            Self::BasicEvening => tr(lang, "Hoàng hôn", "Evening"),
            Self::BasicNight => tr(lang, "Ban đêm", "Night"),
            Self::SpiritCore => tr(lang, "Lõi tinh linh", "Spirit Core"),
            Self::Fluffy => tr(lang, "Bông xốp", "Fluffy"),
            Self::QuicksandGlow => tr(lang, "Cát ánh sáng", "Quicksand Glow"),
            Self::Frosted => tr(lang, "Băng mờ", "Frosted"),
            Self::Titanium => tr(lang, "Titan", "Titanium"),
        }
    }
}

/// User-selectable form choice (Group 1: `BasicAuto` + 4 time overrides; Group 2: 5 Material forms).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum MascotForm {
    #[default]
    BasicAuto = 0,
    BasicMorning = 1,
    BasicNoon = 2,
    BasicEvening = 3,
    BasicNight = 4,
    SpiritCore = 5,
    Fluffy = 6,
    QuicksandGlow = 7,
    Frosted = 8,
    Titanium = 9,
}

impl MascotForm {
    pub const BASIC_CHOICES: [Self; 5] = [
        Self::BasicAuto,
        Self::BasicMorning,
        Self::BasicNoon,
        Self::BasicEvening,
        Self::BasicNight,
    ];

    pub const MATERIAL_CHOICES: [Self; 5] = [
        Self::SpiritCore,
        Self::Fluffy,
        Self::QuicksandGlow,
        Self::Frosted,
        Self::Titanium,
    ];

    #[inline]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::BasicAuto,
            1 => Self::BasicMorning,
            2 => Self::BasicNoon,
            3 => Self::BasicEvening,
            4 => Self::BasicNight,
            5 => Self::SpiritCore,
            6 => Self::Fluffy,
            7 => Self::QuicksandGlow,
            8 => Self::Frosted,
            9 => Self::Titanium,
            _ => Self::BasicAuto,
        }
    }

    #[inline]
    pub const fn resolve(self, hour: u8) -> MascotBaseForm {
        match self {
            Self::BasicAuto => MascotBaseForm::resolve_basic_for_hour(hour),
            Self::BasicMorning => MascotBaseForm::BasicMorning,
            Self::BasicNoon => MascotBaseForm::BasicNoon,
            Self::BasicEvening => MascotBaseForm::BasicEvening,
            Self::BasicNight => MascotBaseForm::BasicNight,
            Self::SpiritCore => MascotBaseForm::SpiritCore,
            Self::Fluffy => MascotBaseForm::Fluffy,
            Self::QuicksandGlow => MascotBaseForm::QuicksandGlow,
            Self::Frosted => MascotBaseForm::Frosted,
            Self::Titanium => MascotBaseForm::Titanium,
        }
    }

    pub fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            Self::BasicAuto => tr(lang, "Tự động (Giờ)", "Auto (Time)"),
            Self::BasicMorning => MascotBaseForm::BasicMorning.label(lang),
            Self::BasicNoon => MascotBaseForm::BasicNoon.label(lang),
            Self::BasicEvening => MascotBaseForm::BasicEvening.label(lang),
            Self::BasicNight => MascotBaseForm::BasicNight.label(lang),
            Self::SpiritCore => MascotBaseForm::SpiritCore.label(lang),
            Self::Fluffy => MascotBaseForm::Fluffy.label(lang),
            Self::QuicksandGlow => MascotBaseForm::QuicksandGlow.label(lang),
            Self::Frosted => MascotBaseForm::Frosted.label(lang),
            Self::Titanium => MascotBaseForm::Titanium.label(lang),
        }
    }
}

/// Available perch anchor targets inside the shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MascotAnchorKind {
    /// Primary default perch next to/on the `(B) Bông` top-left logo badge (always available).
    #[default]
    TopLeftBadge,
    /// Floating Playbar rim (strictly excluded while Queue Sheet is open or intersecting).
    Playbar,
    /// Top bar Search pill edge.
    SearchBar,
    /// Vibe tab Bento Player card rim.
    VibePlayerCard,
}

/// Shell-reported anchor rectangles and exclusion metadata for context-aware perching.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MascotAnchors {
    pub top_left_badge: Option<Rect>,
    pub above_playbar: Option<Rect>,
    pub search_bar: Option<Rect>,
    pub vibe_player_card: Option<Rect>,
    pub queue_sheet_exclusion: Option<Rect>,
    pub queue_open: bool,
}

impl From<crate::ui::state::MascotSlots> for MascotAnchors {
    fn from(slots: crate::ui::state::MascotSlots) -> Self {
        Self {
            top_left_badge: slots.top_left_rect,
            above_playbar: slots.above_player_rect,
            ..Self::default()
        }
    }
}

impl MascotAnchors {
    #[inline]
    fn valid_rect(r: Option<Rect>, min_w: f32, min_h: f32) -> Option<Rect> {
        r.filter(|rect| rect.width() >= min_w && rect.height() >= min_h)
    }

    #[inline]
    pub fn top_left_available(&self) -> bool {
        Self::valid_rect(self.top_left_badge, 12.0, 12.0).is_some()
    }

    #[inline]
    pub fn playbar_intersects_queue(&self) -> bool {
        match (
            Self::valid_rect(self.above_playbar, 24.0, 12.0),
            self.queue_sheet_exclusion,
        ) {
            (Some(bar), Some(q)) if q.is_positive() => bar.intersects(q),
            _ => false,
        }
    }

    /// Playbar is strictly unavailable whenever `queue_open` or the Playbar slot intersects Queue Sheet.
    #[inline]
    pub fn playbar_available(&self) -> bool {
        !self.queue_open
            && Self::valid_rect(self.above_playbar, 24.0, 12.0).is_some()
            && !self.playbar_intersects_queue()
    }

    #[inline]
    pub fn search_available(&self) -> bool {
        Self::valid_rect(self.search_bar, 40.0, 20.0).is_some()
    }

    #[inline]
    pub fn vibe_card_available(&self) -> bool {
        Self::valid_rect(self.vibe_player_card, 80.0, 60.0).is_some()
    }

    pub fn is_available(&self, anchor: MascotAnchorKind) -> bool {
        match anchor {
            MascotAnchorKind::TopLeftBadge => self.top_left_available(),
            MascotAnchorKind::Playbar => self.playbar_available(),
            MascotAnchorKind::SearchBar => self.search_available(),
            MascotAnchorKind::VibePlayerCard => self.vibe_card_available(),
        }
    }

    /// Lists all currently valid perch anchors in priority order (`TopLeftBadge` first).
    pub fn available_list(&self) -> ([MascotAnchorKind; 4], usize) {
        let mut list = [MascotAnchorKind::TopLeftBadge; 4];
        let mut len = 0usize;
        for kind in [
            MascotAnchorKind::TopLeftBadge,
            MascotAnchorKind::Playbar,
            MascotAnchorKind::SearchBar,
            MascotAnchorKind::VibePlayerCard,
        ] {
            if self.is_available(kind) {
                list[len] = kind;
                len += 1;
            }
        }
        (list, len)
    }

    /// Resolves the target anchor given `slot` preference and `current` anchor.
    /// Defaults to `TopLeftBadge` whenever `above_playbar` is `None` (e.g. Vibe tab Intro)
    /// or when Queue Sheet is open.
    pub fn select_anchor(
        &self,
        slot: MascotSlot,
        current: MascotAnchorKind,
    ) -> MascotAnchorKind {
        match slot {
            MascotSlot::TopLeft => MascotAnchorKind::TopLeftBadge,
            MascotSlot::Playbar => {
                if self.playbar_available() {
                    MascotAnchorKind::Playbar
                } else {
                    MascotAnchorKind::TopLeftBadge
                }
            }
            MascotSlot::Auto => {
                if self.is_available(current) {
                    current
                } else {
                    MascotAnchorKind::TopLeftBadge
                }
            }
        }
    }
}

/// Dock perch mode configured by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MascotSlot {
    /// Context-aware perch: defaults to `(B) Bông` badge and hops across valid anchors.
    #[default]
    Auto,
    /// Pinned to the `(B) Bông` top-left logo badge.
    TopLeft,
    /// Prefers Playbar when available (automatically hops to `(B) Bông` when Queue opens or on Vibe).
    Playbar,
}

impl MascotSlot {
    pub const ALL: [Self; 3] = [Self::Auto, Self::TopLeft, Self::Playbar];

    #[inline]
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Auto => 0,
            Self::TopLeft => 1,
            Self::Playbar => 2,
        }
    }

    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::TopLeft,
            2 => Self::Playbar,
            _ => Self::Auto,
        }
    }

    pub fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            Self::Auto => tr(lang, "Tự do (Nhảy neo)", "Context Roam"),
            Self::TopLeft => tr(lang, "Logo (B) Bông", "(B) Bông Badge"),
            Self::Playbar => tr(lang, "Thanh phát nhạc", "Playbar"),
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
            Self::PoolRandom => tr(lang, "Ngẫu nhiên từ nhóm", "Pool Random"),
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
    pub pool_mask: u16,
    pub swap_interval: SwapInterval,
    pub decay_override: f32,
    pub dock_scale: f32,
    pub motion_speed: f32,
    pub partial_decay_active: bool,
    pub full_matrix_active: bool,
    pub melt_active: bool,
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
            partial_decay_active: db.partial_decay_active,
            full_matrix_active: db.full_matrix_active,
            melt_active: db.melt_active,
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
            partial_decay_active: s.partial_decay_active,
            full_matrix_active: s.full_matrix_active,
            melt_active: s.melt_active,
        }
        .sanitize()
    }
}

impl MascotSettings {
    #[inline]
    pub const fn effective_pool_mask(self) -> u16 {
        let masked = self.pool_mask & FULL_POOL_MASK;
        if masked == 0 { FULL_POOL_MASK } else { masked }
    }

    #[inline]
    pub const fn pool_contains(self, form: MascotBaseForm) -> bool {
        (self.effective_pool_mask() & form.bit()) != 0
    }

    /// Toggles `form` inside the random pool while keeping at least one form enabled.
    pub fn toggle_pool_form(&mut self, form: MascotBaseForm) -> bool {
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
    /// Startup hop from center-screen (`~88px`) to the `(B) Bông` badge perch (`~54px`).
    IntroHop { progress: f32 },
    /// Static 0 Hz perch (only wakes during transient bounces, celestial glides, or melt transitions).
    Perched,
    /// Parabolic hop arc between two shell anchors (with optional Ekko afterimage dash).
    AnchorHop {
        progress: f32,
        from: Pos2,
        to_anchor: MascotAnchorKind,
        ekko_dash: bool,
    },
    /// Directional UV-shard transition between two base cloud forms.
    ShatterSwap {
        progress: f32,
        outgoing: MascotBaseForm,
        incoming: MascotBaseForm,
        dir: f32,
    },
}

/// Current eye expression rendered directly onto Layer 2 (zero dark visor box).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EyeExpression {
    Normal,
    Wink { remaining: f32 },
    Happy { remaining: f32 },
    Dizzy { remaining: f32 },
    Sleepy,
}

/// Per-frame external context supplied to [`MascotEngine::step`].
#[derive(Debug, Clone, Copy)]
pub struct MascotFrameContext {
    pub is_playing: bool,
    pub window_hidden: bool,
    pub pointer_offset: Option<egui::Vec2>,
    pub hour: u8,
    pub dt: f32,
}

impl Default for MascotFrameContext {
    fn default() -> Self {
        Self {
            is_playing: false,
            window_hidden: false,
            pointer_offset: None,
            hour: 12,
            dt: 0.0,
        }
    }
}

/// Stateful mascot simulation engine with strict 0 Hz idle settle behavior.
#[derive(Debug, Clone)]
pub struct MascotEngine {
    pub settings: MascotSettings,
    pub active_base_form: MascotBaseForm,
    pub active_anchor: MascotAnchorKind,
    pub last_perch_pos: Option<Pos2>,
    pub last_anchors: MascotAnchors,
    pub lifecycle: MascotLifecycle,
    pub eye_expression: EyeExpression,
    pub decay_progress: f32,
    pub melt_t: f32,
    melt_recovering: bool,
    pub motion: MascotMotion,
    pub settings_dirty: bool,
    tracks_since_swap: u32,
    tracks_since_hop: u32,
    pending_context_hop: bool,
    recent_clicks: Vec<f64>,
    prng_state: u64,
    swap_dir_sign: f32,
    last_needs_repaint: bool,
}

impl Default for MascotEngine {
    fn default() -> Self {
        Self {
            settings: MascotSettings::default(),
            active_base_form: MascotBaseForm::BasicNoon,
            active_anchor: MascotAnchorKind::TopLeftBadge,
            last_perch_pos: None,
            last_anchors: MascotAnchors::default(),
            lifecycle: MascotLifecycle::Perched,
            eye_expression: EyeExpression::Sleepy,
            decay_progress: 0.35,
            melt_t: 0.0,
            melt_recovering: false,
            motion: MascotMotion::new_settled(),
            settings_dirty: false,
            tracks_since_swap: 0,
            tracks_since_hop: 0,
            pending_context_hop: false,
            recent_clicks: Vec::new(),
            prng_state: DEFAULT_PRNG_SEED,
            swap_dir_sign: 1.0,
            last_needs_repaint: false,
        }
    }
}

impl MascotEngine {
    /// Applies database settings and optionally kicks off the startup intro hop.
    pub fn apply_db_settings(&mut self, db: MascotDbSettings, trigger_startup_intro: bool) {
        self.settings = MascotSettings::from(db);
        let hour = bong::db::local_now().hour;
        match self.settings.form_mode {
            MascotFormMode::Fixed => {
                self.active_base_form = self.settings.fixed_form.resolve(hour);
            }
            MascotFormMode::PoolRandom => {
                if !self.settings.pool_contains(self.active_base_form) {
                    let mask = self.settings.effective_pool_mask();
                    if let Some(first) = MascotBaseForm::ALL
                        .into_iter()
                        .find(|f| (mask & f.bit()) != 0)
                    {
                        self.active_base_form = first;
                    }
                }
            }
        }
        self.active_anchor = MascotAnchorKind::TopLeftBadge;
        self.decay_progress = self.settings.decay_override.clamp(0.0, 1.0);
        self.melt_t = if self.settings.melt_active { 1.0 } else { 0.0 };
        self.melt_recovering = false;
        self.motion.melt_spring.snap(self.melt_t);
        self.settings_dirty = false;

        if trigger_startup_intro && self.settings.enabled && self.settings.intro_enabled {
            self.trigger_intro();
        } else {
            self.lifecycle = MascotLifecycle::Perched;
            self.eye_expression = EyeExpression::Sleepy;
            self.motion = MascotMotion::new_settled();
            self.motion.melt_spring.snap(self.melt_t);
            self.last_needs_repaint = false;
        }
    }

    /// Consumes and returns whether in-memory mascot settings need persisting to SQLite.
    pub fn take_settings_dirty(&mut self) -> bool {
        let dirty = self.settings_dirty;
        self.settings_dirty = false;
        dirty
    }

    /// Reports whether the previous `step` call requires another animation frame (`false` = 0 Hz idle).
    #[inline]
    pub const fn needs_repaint(&self) -> bool {
        self.last_needs_repaint
    }

    /// Returns `true` only when a transient animation or unsettled spring is active.
    #[inline]
    pub const fn is_transitioning(&self) -> bool {
        self.settings.enabled && self.last_needs_repaint
    }

    /// Enables or disables the mascot, settling immediately at 0 Hz when turned off.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.settings.enabled = enabled;
        self.settings_dirty = true;
        if !enabled {
            self.lifecycle = MascotLifecycle::Perched;
            self.eye_expression = EyeExpression::Sleepy;
            self.motion = MascotMotion::new_settled();
            self.melt_recovering = false;
            self.recent_clicks.clear();
            self.last_needs_repaint = false;
        } else {
            self.last_needs_repaint = true;
        }
    }

    /// Starts the center-screen (`~88px`) intro hop up to the `(B) Bông` badge (`~54px`).
    pub fn trigger_intro(&mut self) {
        if !self.settings.enabled {
            return;
        }
        self.active_anchor = MascotAnchorKind::TopLeftBadge;
        self.lifecycle = MascotLifecycle::IntroHop { progress: 0.0 };
        self.eye_expression = EyeExpression::Normal;
        self.motion.impulse_hop(0.8);
        self.last_needs_repaint = true;
    }

    /// Previews a `ShatterSwap` transition (toggling `PartialDecay` if needed).
    pub fn trigger_decay_swap(&mut self) {
        if !self.settings.enabled {
            return;
        }
        let incoming = self.pick_next_pool_form(true);
        self.start_swap(incoming);
    }

    /// Swaps to a random distinct base form from the enabled pool.
    pub fn trigger_random_form(&mut self) {
        if !self.settings.enabled {
            return;
        }
        let incoming = self.pick_next_pool_form(false);
        if incoming != self.active_base_form {
            self.start_swap(incoming);
        }
    }

    /// Switches settings to `Fixed` mode on `choice` and transitions to its resolved base form.
    pub fn set_fixed_form(&mut self, choice: MascotForm, hour: u8) {
        self.settings.form_mode = MascotFormMode::Fixed;
        self.settings.fixed_form = choice;
        self.settings_dirty = true;
        let resolved = choice.resolve(hour);
        if !self.settings.enabled {
            self.active_base_form = resolved;
            self.last_needs_repaint = false;
            return;
        }
        if self.active_base_form != resolved {
            self.start_swap(resolved);
        } else {
            self.motion.impulse_bounce(0.75);
            self.last_needs_repaint = true;
        }
    }

    /// Sets manual `PartialDecay` glitch intensity (`0.0..=1.0`).
    pub fn set_decay_override(&mut self, val: f32) {
        let clamped = if val.is_finite() {
            val.clamp(0.0, 1.0)
        } else {
            0.35
        };
        self.settings.decay_override = clamped;
        self.decay_progress = clamped;
        self.settings_dirty = true;
        self.last_needs_repaint = self.settings.enabled;
    }

    /// Toggles `PartialDecay` effect on top of any of the 9 base forms.
    pub fn set_partial_decay_active(&mut self, active: bool) {
        self.settings.partial_decay_active = active;
        if active {
            self.settings.full_matrix_active = false;
            if self.settings.melt_active || self.melt_t > 0.001 {
                self.settings.melt_active = false;
                self.melt_recovering = true;
                self.motion.start_melt_recovery(self.melt_t);
            }
            self.decay_progress = self.settings.decay_override.clamp(0.0, 1.0);
        }
        self.settings_dirty = true;
        self.motion.impulse_bounce(0.6);
        self.last_needs_repaint = self.settings.enabled;
    }

    /// Toggles `FullMatrix` luminance-grid effect on top of any of the 9 base forms.
    pub fn set_full_matrix_active(&mut self, active: bool) {
        self.settings.full_matrix_active = active;
        if active {
            self.settings.partial_decay_active = false;
            if self.settings.melt_active || self.melt_t > 0.001 {
                self.settings.melt_active = false;
                self.melt_recovering = true;
                self.motion.start_melt_recovery(self.melt_t);
            }
        }
        self.settings_dirty = true;
        self.motion.impulse_bounce(0.6);
        self.last_needs_repaint = self.settings.enabled;
    }

    /// Toggles the 3-Zone Controlled Melt effect (`0.0 -> 1.0` over `~0.8s`, settling to `0Hz`).
    pub fn set_melt_active(&mut self, active: bool) {
        self.settings.melt_active = active;
        self.settings_dirty = true;
        if active {
            self.settings.full_matrix_active = false;
            self.settings.partial_decay_active = false;
            self.melt_recovering = false;
            self.motion.melt_spring.snap(self.melt_t);
            self.last_needs_repaint = self.settings.enabled;
        } else if self.melt_t > 0.001 {
            self.melt_recovering = true;
            self.motion.start_melt_recovery(self.melt_t);
            self.last_needs_repaint = self.settings.enabled;
        }
    }

    /// Triggers a context-aware hop to another currently available anchor.
    pub fn trigger_hop_next_anchor(&mut self, anchors: &MascotAnchors, ekko_dash: bool) {
        if !self.settings.enabled {
            return;
        }
        let (list, len) = anchors.available_list();
        if len <= 1 {
            self.motion.impulse_hop(0.85);
            self.last_needs_repaint = true;
            return;
        }
        let cur_idx = list[..len]
            .iter()
            .position(|&a| a == self.active_anchor)
            .unwrap_or(0);
        let next_anchor = list[(cur_idx + 1) % len];
        self.start_anchor_hop(next_anchor, ekko_dash);
    }

    /// Synchronizes active perch anchor with live shell anchors and Queue Sheet exclusion.
    ///
    /// If Queue Sheet opens while perched on Playbar, smoothly hops back to `(B) Bông` badge.
    pub fn sync_anchors(&mut self, anchors: &MascotAnchors) {
        if !self.settings.enabled {
            return;
        }
        if matches!(self.lifecycle, MascotLifecycle::IntroHop { .. }) {
            return;
        }

        if self.pending_context_hop && self.settings.dock_slot == MascotSlot::Auto {
            self.pending_context_hop = false;
            self.trigger_hop_next_anchor(anchors, true);
            return;
        }

        let desired = anchors.select_anchor(self.settings.dock_slot, self.active_anchor);
        if desired != self.active_anchor {
            // Avoid interrupting an active hop already heading to `desired`.
            let already_heading = matches!(
                self.lifecycle,
                MascotLifecycle::AnchorHop { to_anchor, .. } if to_anchor == desired
            );
            if !already_heading {
                self.start_anchor_hop(desired, false);
            }
        }
    }

    /// Launches a smooth parabolic hop (or crisp Ekko dash) toward `target`.
    pub fn start_anchor_hop(&mut self, target: MascotAnchorKind, ekko_dash: bool) {
        if let Some(from) = self.last_perch_pos {
            let target_hint = match target {
                MascotAnchorKind::TopLeftBadge => self.last_anchors.top_left_badge,
                MascotAnchorKind::Playbar => self.last_anchors.above_playbar,
                MascotAnchorKind::SearchBar => self.last_anchors.search_bar,
                MascotAnchorKind::VibePlayerCard => self.last_anchors.vibe_player_card,
            };
            if let Some(rect) = target_hint {
                let dx = rect.center().x - from.x;
                if dx.abs() > 8.0 {
                    self.motion.impulse_lateral_lag(dx.signum());
                }
            }
            self.lifecycle = MascotLifecycle::AnchorHop {
                progress: 0.0,
                from,
                to_anchor: target,
                ekko_dash,
            };
            self.motion.impulse_hop(if ekko_dash { 0.95 } else { 0.75 });
            self.last_needs_repaint = true;
        } else {
            self.active_anchor = target;
        }
    }

    /// Handles track transitions for `PoolRandom` swapping and occasional context-aware hops.
    pub fn on_track_changed(&mut self) {
        if !self.settings.enabled {
            return;
        }
        if self.settings.form_mode == MascotFormMode::PoolRandom {
            if let Some(threshold) = self.settings.swap_interval.tracks_threshold() {
                self.tracks_since_swap = self.tracks_since_swap.saturating_add(1);
                if self.tracks_since_swap >= threshold {
                    self.tracks_since_swap = 0;
                    self.trigger_random_form();
                }
            }
        }
        if self.settings.dock_slot == MascotSlot::Auto {
            self.tracks_since_hop = self.tracks_since_hop.saturating_add(1);
            if self.tracks_since_hop >= 2 {
                self.tracks_since_hop = 0;
                self.pending_context_hop = true;
            }
        }
    }

    /// Plays a brief wink (`| <`) and joyful hop when the user likes a track.
    pub fn on_track_liked(&mut self) {
        if !self.settings.enabled {
            return;
        }
        self.eye_expression = EyeExpression::Wink { remaining: 1.1 };
        self.motion.impulse_hop(1.1);
        self.last_needs_repaint = true;
    }

    /// Handles a mascot click/poke:
    /// - If melted (`melt_t > 0.05` or `melt_active`), snaps `melt_t` back `1.0 -> 0.0`
    ///   with a snappy spring overshoot bounce!
    /// - Otherwise tracks rapid clicks (`>= 4` in `1.5s` -> `Dizzy`) and triggers a `ShatterSwap`
    ///   or joyful bounce.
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

        // Clicking a melted mascot snaps it back with a snappy spring overshoot bounce.
        if self.settings.melt_active || self.melt_t > 0.05 {
            self.settings.melt_active = false;
            self.settings_dirty = true;
            self.melt_recovering = true;
            self.motion.start_melt_recovery(self.melt_t.max(0.15));
            self.eye_expression = EyeExpression::Happy { remaining: 0.95 };
            self.last_needs_repaint = true;
            return;
        }

        if self.recent_clicks.len() >= 4 {
            self.eye_expression = EyeExpression::Dizzy { remaining: 2.2 };
            self.motion.impulse_bounce(1.65);
        } else {
            self.eye_expression = EyeExpression::Happy { remaining: 0.9 };
            self.motion.impulse_bounce(1.0);
        }

        if let MascotLifecycle::ShatterSwap {
            progress, incoming, ..
        } = self.lifecycle
        {
            if progress >= 0.34 {
                self.active_base_form = incoming;
            }
        }

        let incoming = self.pick_next_pool_form(true);
        if incoming != self.active_base_form {
            self.start_swap(incoming);
        } else {
            self.last_needs_repaint = true;
        }
    }

    /// Advances transient animations, melt lifecycle, and springs.
    ///
    /// Returns `true` ONLY while a short transient animation or spring is active;
    /// returns `false` when perched and settled (**0 Hz idle GPU**).
    pub fn step(&mut self, ctx: MascotFrameContext) -> bool {
        if !self.settings.enabled || ctx.window_hidden {
            self.last_needs_repaint = false;
            return false;
        }

        // Keep `BasicAuto` synchronized with local time of day when in Fixed mode.
        if self.settings.form_mode == MascotFormMode::Fixed
            && self.settings.fixed_form == MascotForm::BasicAuto
            && !matches!(self.lifecycle, MascotLifecycle::ShatterSwap { .. })
        {
            let target_basic = MascotBaseForm::resolve_basic_for_hour(ctx.hour);
            if self.active_base_form != target_basic {
                self.active_base_form = target_basic;
            }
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

        let expr_active = self.step_expression(dt, ctx.is_playing);
        let melt_active_anim = self.step_melt(dt, speed);
        let dizzy_active = matches!(self.eye_expression, EyeExpression::Dizzy { .. });
        let springs_active =
            self.motion
                .step_springs(dt, speed, ctx.pointer_offset, dizzy_active);

        let lifecycle_active = match self.lifecycle {
            MascotLifecycle::IntroHop { progress } => {
                let next = (progress + dt * speed / INTRO_DURATION_SECS).clamp(0.0, 1.0);
                if next >= 1.0 {
                    self.lifecycle = MascotLifecycle::Perched;
                    self.motion.impulse_bounce(0.65);
                    if !ctx.is_playing && !expr_active {
                        self.eye_expression = EyeExpression::Sleepy;
                    }
                } else {
                    self.lifecycle = MascotLifecycle::IntroHop { progress: next };
                }
                true
            }
            MascotLifecycle::AnchorHop {
                progress,
                from,
                to_anchor,
                ekko_dash,
            } => {
                let dur = if ekko_dash {
                    EKKO_DASH_DURATION_SECS
                } else {
                    HOP_DURATION_SECS
                };
                let next = (progress + dt * speed / dur).clamp(0.0, 1.0);
                if next >= 1.0 {
                    self.active_anchor = to_anchor;
                    self.lifecycle = MascotLifecycle::Perched;
                    self.motion.impulse_bounce(0.75);
                } else {
                    self.lifecycle = MascotLifecycle::AnchorHop {
                        progress: next,
                        from,
                        to_anchor,
                        ekko_dash,
                    };
                }
                true
            }
            MascotLifecycle::ShatterSwap {
                progress,
                outgoing,
                incoming,
                dir,
            } => {
                let next = (progress + dt * speed / SWAP_DURATION_SECS).clamp(0.0, 1.0);
                self.motion.glitch_phase += dt * speed * 8.0;
                if next >= 1.0 {
                    self.active_base_form = incoming;
                    self.lifecycle = MascotLifecycle::Perched;
                    self.motion.impulse_bounce(0.5);
                } else {
                    self.lifecycle = MascotLifecycle::ShatterSwap {
                        progress: next,
                        outgoing,
                        incoming,
                        dir,
                    };
                }
                true
            }
            MascotLifecycle::Perched => {
                if !expr_active {
                    self.eye_expression = if ctx.is_playing && self.melt_t < 0.35 {
                        EyeExpression::Normal
                    } else {
                        EyeExpression::Sleepy
                    };
                }
                false
            }
        };

        let needs_repaint = lifecycle_active || melt_active_anim || springs_active || expr_active;
        self.last_needs_repaint = needs_repaint;
        needs_repaint
    }

    fn step_melt(&mut self, dt: f32, speed: f32) -> bool {
        if self.settings.melt_active {
            self.melt_recovering = false;
            if self.melt_t < 1.0 {
                self.melt_t = (self.melt_t + dt * speed / MELT_ANIM_DURATION_SECS).clamp(0.0, 1.0);
                self.motion.melt_spring.snap(self.melt_t);
                return self.melt_t < 1.0;
            }
            // Settled at static 1.0 pose -> 0 Hz idle!
            self.melt_t = 1.0;
            return false;
        }

        if self.melt_recovering {
            let moving = self
                .motion
                .melt_spring
                .step_waking(dt * speed, 1.0 / 60.0);
            self.melt_t = self.motion.melt_spring.value.clamp(0.0, 1.0);
            if !moving {
                self.melt_recovering = false;
                self.melt_t = 0.0;
                self.motion.melt_spring.snap(0.0);
            }
            return moving;
        }

        if self.melt_t > 0.0 {
            self.melt_t = (self.melt_t - dt * speed / 0.35).clamp(0.0, 1.0);
            self.motion.melt_spring.snap(self.melt_t);
            return self.melt_t > 0.0;
        }
        false
    }

    fn start_swap(&mut self, incoming: MascotBaseForm) {
        if let MascotLifecycle::ShatterSwap {
            progress,
            incoming: prev_in,
            ..
        } = self.lifecycle
        {
            if progress >= 0.34 {
                self.active_base_form = prev_in;
            }
        }
        let dir = self.swap_dir_sign;
        self.swap_dir_sign = -self.swap_dir_sign;
        self.lifecycle = MascotLifecycle::ShatterSwap {
            progress: 0.0,
            outgoing: self.active_base_form,
            incoming,
            dir,
        };
        self.last_needs_repaint = true;
    }

    fn pick_next_pool_form(&mut self, allow_all_fallback: bool) -> MascotBaseForm {
        let mask = self.settings.effective_pool_mask();
        let mut candidates = [MascotBaseForm::BasicNoon; 9];
        let mut count = 0usize;
        for form in MascotBaseForm::ALL {
            if (mask & form.bit()) != 0 && form != self.active_base_form {
                candidates[count] = form;
                count += 1;
            }
        }
        if count > 0 {
            let idx = (next_random_u64(&mut self.prng_state) as usize) % count;
            return candidates[idx];
        }
        if allow_all_fallback {
            let next_idx = (self.active_base_form.index() + 1) % MascotBaseForm::ALL.len();
            MascotBaseForm::ALL[next_idx]
        } else {
            self.active_base_form
        }
    }

    fn step_expression(&mut self, dt: f32, is_playing: bool) -> bool {
        let rest_eye = if is_playing && self.melt_t < 0.35 {
            EyeExpression::Normal
        } else {
            EyeExpression::Sleepy
        };
        match self.eye_expression {
            EyeExpression::Wink { remaining } => {
                let next = remaining - dt;
                if next <= 0.0 {
                    self.eye_expression = rest_eye;
                    false
                } else {
                    self.eye_expression = EyeExpression::Wink { remaining: next };
                    true
                }
            }
            EyeExpression::Happy { remaining } => {
                let next = remaining - dt;
                if next <= 0.0 {
                    self.eye_expression = rest_eye;
                    false
                } else {
                    self.eye_expression = EyeExpression::Happy { remaining: next };
                    true
                }
            }
            EyeExpression::Dizzy { remaining } => {
                let next = remaining - dt;
                if next <= 0.0 {
                    self.eye_expression = rest_eye;
                    false
                } else {
                    self.eye_expression = EyeExpression::Dizzy { remaining: next };
                    true
                }
            }
            EyeExpression::Normal | EyeExpression::Sleepy => false,
        }
    }
}
