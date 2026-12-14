use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::Color32;
use serde::{Deserialize, Serialize};

use crate::ui::ThemeFamily;
use crate::ui::fonts::{FontChoice, FontWeight, UiFontFamily};

pub const YTM_IDLE_ACCENT: Color32 = Color32::from_rgb(0xFF, 0x30, 0x48);
pub const FLUENT_FALLBACK_ACCENT: Color32 = Color32::from_rgb(0x60, 0xCD, 0xFF);
pub const QUEUE_DRAWER_DEFAULT_W: f32 = 340.0;
/// Background / cover-sync crossfade (smooth cubic ease-in-out) shared by every preset.
pub const BACKDROP_CROSSFADE_SECS: f32 = 1.5;
pub const QUEUE_DRAWER_MIN_W: f32 = 260.0;
pub const QUEUE_DRAWER_MAX_W: f32 = 520.0;

const fn default_queue_drawer_width() -> f32 {
    QUEUE_DRAWER_DEFAULT_W
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassSpec {
    pub blur_px: f32,
    pub saturate: f32,
    pub contrast: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrostedGlassRequest {
    pub rect: egui::Rect,
    pub corner_radius: f32,
    pub blur_px: f32,
    pub saturate: f32,
    pub contrast: f32,
    pub opacity: f32,
    pub contained: bool,
    pub fade: f32,
    pub feather: f32,
}

pub fn paint_frosted_glass(
    painter: &egui::Painter,
    rect: egui::Rect,
    corner_radius: f32,
    glass: GlassSpec,
    opacity: f32,
) {
    paint_frosted_glass_ex(painter, rect, corner_radius, glass, opacity, false, 0.0, 0.0);
}

#[allow(clippy::too_many_arguments)]
pub fn paint_frosted_glass_ex(
    painter: &egui::Painter,
    rect: egui::Rect,
    corner_radius: f32,
    glass: GlassSpec,
    opacity: f32,
    contained: bool,
    fade: f32,
    feather: f32,
) {
    let op = opacity.clamp(0.0, 1.0);
    if op <= 0.005 || rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    painter.add(egui::Shape::Callback(egui::PaintCallback {
        rect,
        callback: Arc::new(FrostedGlassRequest {
            rect,
            corner_radius: corner_radius.max(0.0),
            blur_px: glass.blur_px.max(0.0),
            saturate: glass.saturate.max(0.0),
            contrast: glass.contrast.max(0.0),
            opacity: op,
            contained,
            fade: fade.max(0.0),
            feather: feather.max(0.0),
        }),
    }));
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowLook {
    pub height: f32,
    pub radius: u8,
    pub hover_alpha: f32,
    pub current_alpha: f32,
    pub current_bar_px: f32,
    pub hover_scale: f32,
    pub accent_playing_title: bool,
    /// Black veil over a hovered row thumbnail so the white play triangle stays legible.
    pub image_dim: f32,
}

impl RowLook {
    pub const BASE: Self = Self {
        height: 56.0,
        radius: 14,
        hover_alpha: 0.07,
        current_alpha: 0.07,
        current_bar_px: 0.0,
        hover_scale: 1.0,
        accent_playing_title: false,
        image_dim: 0.5,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CardPlayStyle {
    #[default]
    PrimaryFab,
    CircleWhiteBlack,
    BareCenter,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardLook {
    pub hover_scale: f32,
    pub hover_shadow: Option<[f32; 3]>,
    pub image_zoom: f32,
    pub image_dim: f32,
    pub image_outline: f32,
    pub hover_bg_alpha: f32,
    pub play_style: CardPlayStyle,
    pub play_glyph_px: f32,
    pub shadow_rest: bool,
    pub subtitle_alpha: f32,
}

impl CardLook {
    pub const BASE: Self = Self {
        hover_scale: 1.0,
        hover_shadow: None,
        image_zoom: 0.0,
        image_dim: 0.36,
        image_outline: 0.0,
        hover_bg_alpha: 0.0,
        play_style: CardPlayStyle::PrimaryFab,
        play_glyph_px: 14.0,
        shadow_rest: false,
        subtitle_alpha: 1.0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NavItemLook {
    pub hover_alpha: f32,
    pub selected_alpha: f32,
    pub slide_px: f32,
}

impl NavItemLook {
    pub const BASE: Self = Self {
        hover_alpha: 0.06,
        selected_alpha: 0.09,
        slide_px: 0.0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlsLook {
    pub hover_scale: f32,
    pub play_hover_scale: f32,
    pub like_hover_scale: f32,
    pub cover_play_hover: f32,
    pub volume_on_hover: bool,
}

impl ControlsLook {
    pub const BASE: Self = Self {
        hover_scale: 1.0,
        play_hover_scale: 1.05,
        like_hover_scale: 1.0,
        cover_play_hover: 1.08,
        volume_on_hover: false,
    };
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuLook {
    pub hover_alpha: f32,
    pub item_slide: f32,
}

impl MenuLook {
    pub const BASE: Self = Self {
        hover_alpha: 0.10,
        item_slide: 0.0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QueueLook {
    pub radius: u8,
    pub thumb_radius: u8,
    pub side_pad: f32,
    pub surface_alpha: f32,
}

impl QueueLook {
    pub const BASE: Self = Self {
        radius: 14,
        thumb_radius: 6,
        side_pad: 14.0,
        surface_alpha: 0.86,
    };
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VectorIcon {
    pub view: [f32; 2],
    pub origin: [f32; 2],
    pub d: &'static str,
    pub flip: bool,
    pub stroke: f32,
}

impl VectorIcon {
    pub const fn filled(view: [f32; 2], d: &'static str) -> Self {
        Self {
            view,
            origin: [0.0, 0.0],
            d,
            flip: false,
            stroke: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PresetIconSet {
    pub home: Option<VectorIcon>,
    pub explore: Option<VectorIcon>,
    pub library: Option<VectorIcon>,
    pub previous: Option<VectorIcon>,
    pub next: Option<VectorIcon>,
    pub up_next: Option<VectorIcon>,
    pub music_note: Option<VectorIcon>,
}

impl PresetIconSet {
    pub const NONE: Self = Self {
        home: None,
        explore: None,
        library: None,
        previous: None,
        next: None,
        up_next: None,
        music_note: None,
    };
}

const APPLE_MUSIC_NEXT_D: &str = "M18.14 20.68c.365 0 .672-.107 1.038-.323l8.508-4.997c.623-.365.938-.814.938-1.37 0-.564-.307-.988-.938-1.361l-8.508-4.997c-.366-.216-.68-.324-1.046-.324-.73 0-1.337.556-1.337 1.569v4.773c-.108-.399-.406-.73-.904-1.021L7.382 7.632c-.357-.216-.672-.324-1.037-.324-.73 0-1.345.556-1.345 1.569v10.235c0 1.013.614 1.569 1.345 1.569.365 0 .68-.108 1.037-.324l8.509-4.997c.49-.29.796-.631.904-1.038v4.79c0 1.013.615 1.569 1.345 1.569z";
const APPLE_MUSIC_UP_NEXT_D: &str = "M2.634 5.537a.906.906 0 1 0 0-1.813.906.906 0 1 0 0 1.813zm3.192-.325h9.865a.576.576 0 0 0 .585-.578.578.578 0 0 0-.585-.585H5.826a.574.574 0 0 0-.585.585c0 .325.253.578.585.578zM2.634 9.906c.506 0 .91-.404.91-.91a.906.906 0 0 0-.91-.91.906.906 0 0 0-.91.91c0 .506.405.91.91.91zm3.192-.325h9.865a.582.582 0 1 0 0-1.162H5.826a.572.572 0 0 0-.585.577c0 .325.253.585.585.585zm-3.192 4.694a.91.91 0 1 0-.001-1.82.91.91 0 0 0 0 1.82zm3.192-.332h9.865a.576.576 0 0 0 .585-.577.578.578 0 0 0-.585-.585H5.826a.574.574 0 0 0-.585.585c0 .324.253.577.585.577z";

const APPLE_MUSIC_ICONS: PresetIconSet = PresetIconSet {
    home: Some(VectorIcon::filled(
        [24.0, 24.0],
        "M5.93 20.16a1.94 1.94 0 0 1-1.43-.502c-.334-.335-.502-.794-.502-1.393v-7.142c0-.362.062-.688.177-.953.123-.264.326-.529.6-.75l6.145-5.157c.176-.141.344-.247.52-.318.176-.07.362-.105.564-.105.194 0 .388.035.565.105.176.07.352.177.52.318l6.146 5.158c.273.23.467.476.59.75.124.264.177.59.177.96v7.134c0 .59-.159 1.058-.503 1.393-.335.335-.811.503-1.428.503H5.929Zm12.14-1.172c.221 0 .406-.07.547-.212a.688.688 0 0 0 .22-.511v-7.142c0-.177-.026-.344-.087-.459a.97.97 0 0 0-.265-.353l-6.154-5.149a.756.756 0 0 0-.177-.115.37.37 0 0 0-.15-.035.37.37 0 0 0-.158.035l-.177.115-6.145 5.15a.982.982 0 0 0-.274.352 1.13 1.13 0 0 0-.088.468v7.133c0 .203.08.379.23.511a.744.744 0 0 0 .546.212h12.133Zm-8.323-4.7c0-.176.062-.326.177-.432a.6.6 0 0 1 .423-.159h3.315c.176 0 .326.053.432.16s.159.255.159.431v4.973H9.756v-4.973Z",
    )),
    explore: Some(VectorIcon::filled(
        [24.0, 24.0],
        "M9.92 11.354c.966 0 1.453-.487 1.453-1.49v-3.4c0-1.004-.487-1.483-1.453-1.483H6.452C5.487 4.981 5 5.46 5 6.464v3.4c0 1.003.487 1.49 1.452 1.49zm7.628 0c.965 0 1.452-.487 1.452-1.49v-3.4c0-1.004-.487-1.483-1.452-1.483h-3.46c-.974 0-1.46.479-1.46 1.483v3.4c0 1.003.486 1.49 1.46 1.49zm-7.65-1.073h-3.43c-.266 0-.396-.137-.396-.418v-3.4c0-.273.13-.41.396-.41h3.43c.265 0 .402.137.402.41v3.4c0 .281-.137.418-.403.418zm7.634 0h-3.43c-.273 0-.402-.137-.402-.418v-3.4c0-.273.129-.41.403-.41h3.43c.265 0 .395.137.395.41v3.4c0 .281-.13.418-.396.418zm-7.612 8.7c.966 0 1.453-.48 1.453-1.483v-3.407c0-.996-.487-1.483-1.453-1.483H6.452c-.965 0-1.452.487-1.452 1.483v3.407c0 1.004.487 1.483 1.452 1.483zm7.628 0c.965 0 1.452-.48 1.452-1.483v-3.407c0-.996-.487-1.483-1.452-1.483h-3.46c-.974 0-1.46.487-1.46 1.483v3.407c0 1.004.486 1.483 1.46 1.483zm-7.65-1.072h-3.43c-.266 0-.396-.137-.396-.41v-3.4c0-.282.13-.418.396-.418h3.43c.265 0 .402.136.402.418v3.4c0 .273-.137.41-.403.41zm7.634 0h-3.43c-.273 0-.402-.137-.402-.41v-3.4c0-.282.129-.418.403-.418h3.43c.265 0 .395.136.395.418v3.4c0 .273-.13.41-.396.41z",
    )),
    library: Some(VectorIcon::filled(
        [24.0, 24.0],
        "M5.55 8.73H7.4c.45 0 .8-.13 1.06-.38.25-.26.37-.62.37-1.1V5.5c0-.46-.12-.83-.37-1.08-.26-.26-.6-.39-1.06-.39H5.55c-.45 0-.8.13-1.06.39-.25.25-.37.62-.37 1.08v1.77c0 .47.12.83.37 1.09.26.25.6.38 1.06.38Zm.16-1.14c-.15 0-.26-.04-.34-.12-.07-.07-.1-.2-.1-.35V5.63c0-.15.03-.27.1-.35.08-.07.2-.11.34-.11h1.52c.14 0 .25.04.34.11.08.08.12.2.12.35v1.49c0 .16-.04.28-.12.35a.46.46 0 0 1-.34.12H5.7Zm5.62 1.14h1.84c.46 0 .8-.13 1.06-.38.25-.26.37-.62.37-1.1V5.5c0-.46-.12-.83-.37-1.08a1.4 1.4 0 0 0-1.06-.39h-1.84c-.45 0-.8.13-1.05.39A1.5 1.5 0 0 0 9.9 5.5v1.77c0 .47.13.83.38 1.09.25.25.6.38 1.05.38Zm.16-1.14c-.15 0-.26-.04-.34-.12-.07-.07-.11-.2-.11-.35V5.63c0-.15.04-.27.11-.35.08-.07.19-.11.34-.11h1.53c.14 0 .25.04.33.11.08.08.11.2.11.35v1.49c0 .16-.04.28-.11.35-.08.08-.2.12-.33.12h-1.53Zm5.63 1.14h1.84c.45 0 .8-.13 1.06-.38.25-.26.38-.62.38-1.1V5.5c0-.46-.13-.83-.38-1.08-.25-.26-.6-.39-1.06-.39h-1.84c-.45 0-.8.13-1.05.39-.26.25-.38.62-.38 1.08v1.77c0 .47.12.83.38 1.09.25.25.6.38 1.05.38Zm.16-1.14c-.15 0-.26-.04-.34-.12-.08-.07-.12-.2-.12-.35V5.63c0-.15.04-.27.12-.35.08-.07.2-.11.34-.11h1.52c.14 0 .25.04.33.11.08.08.12.2.12.35v1.49c0 .16-.04.28-.12.35-.07.08-.18.12-.33.12h-1.52ZM5.55 14.35H7.4c.45 0 .8-.13 1.06-.38.25-.26.37-.62.37-1.08V11.1c0-.47-.12-.83-.37-1.09-.26-.25-.6-.38-1.06-.38H5.55c-.45 0-.8.13-1.06.38-.25.26-.37.62-.37 1.09v1.78c0 .46.12.82.37 1.08.26.25.6.38 1.06.38Zm.16-1.14c-.15 0-.26-.04-.34-.12-.07-.08-.1-.2-.1-.35v-1.5c0-.15.03-.26.1-.34.08-.08.2-.12.34-.12h1.52c.14 0 .25.04.34.12.08.08.12.2.12.34v1.5c0 .15-.04.27-.12.35a.45.45 0 0 1-.34.12H5.7Zm5.62 1.14h1.84c.46 0 .8-.13 1.06-.38.25-.26.37-.62.37-1.08V11.1c0-.47-.12-.83-.37-1.09a1.4 1.4 0 0 0-1.06-.38h-1.84c-.45 0-.8.13-1.05.38-.25.26-.38.62-.38 1.09v1.78c0 .46.13.82.38 1.08.25.25.6.38 1.05.38Zm.16-1.14c-.15 0-.26-.04-.34-.12a.523.523 0 0 1-.11-.35v-1.5c0-.15.04-.26.11-.34.08-.08.19-.12.34-.12h1.53c.14 0 .25.04.33.12.08.08.11.2.11.34v1.5c0 .15-.04.27-.11.35-.08.08-.2.12-.33.12h-1.53Zm5.63 1.14h1.84c.45 0 .8-.13 1.06-.38.25-.26.38-.62.38-1.08V11.1c0-.47-.13-.83-.38-1.09-.25-.25-.6-.38-1.06-.38h-1.84c-.45 0-.8.13-1.05.38-.26.26-.38.62-.38 1.09v1.78c0 .46.12.82.38 1.08.25.25.6.38 1.05.38Zm.16-1.14c-.15 0-.26-.04-.34-.12-.08-.08-.12-.2-.12-.35v-1.5c0-.15.04-.26.12-.34.08-.08.2-.12.34-.12h1.52c.14 0 .25.04.33.12.08.08.12.2.12.34v1.5c0 .15-.04.27-.12.35-.07.08-.18.12-.33.12h-1.52ZM5.55 19.97H7.4c.45 0 .8-.13 1.06-.38.25-.26.37-.62.37-1.1v-1.76c0-.47-.12-.83-.37-1.09-.26-.25-.6-.38-1.06-.38H5.55c-.45 0-.8.13-1.06.38-.25.26-.37.62-.37 1.09v1.77c0 .47.12.83.37 1.09.26.25.6.38 1.06.38Zm.16-1.15c-.15 0-.26-.04-.34-.11-.07-.08-.1-.2-.1-.35v-1.49c0-.16.03-.28.1-.36.08-.07.2-.11.34-.11h1.52c.14 0 .25.04.34.11.08.08.12.2.12.36v1.49c0 .15-.04.27-.12.35a.46.46 0 0 1-.34.11H5.7Zm5.62 1.15h1.84c.46 0 .8-.13 1.06-.38.25-.26.37-.62.37-1.1v-1.76c0-.47-.12-.83-.37-1.09a1.4 1.4 0 0 0-1.06-.38h-1.84c-.45 0-.8.13-1.05.38-.25.26-.38.62-.38 1.09v1.77c0 .47.13.83.38 1.09.25.25.6.38 1.05.38Zm.16-1.15c-.15 0-.26-.04-.34-.11a.523.523 0 0 1-.11-.35v-1.49c0-.16.04-.28.11-.36.08-.07.19-.11.34-.11h1.53c.14 0 .25.04.33.11.08.08.11.2.11.36v1.49c0 .15-.04.27-.11.35-.08.07-.2.11-.33.11h-1.53Zm5.63 1.15h1.84c.45 0 .8-.13 1.06-.38.25-.26.38-.62.38-1.1v-1.76c0-.47-.13-.83-.38-1.09-.25-.25-.6-.38-1.06-.38h-1.84c-.45 0-.8.13-1.05.38-.26.26-.38.62-.38 1.09v1.77c0 .47.12.83.38 1.09.25.25.6.38 1.05.38Zm.16-1.15c-.15 0-.26-.04-.34-.11-.08-.08-.12-.2-.12-.35v-1.49c0-.16.04-.28.12-.36.08-.07.2-.11.34-.11h1.52c.14 0 .25.04.33.11.08.08.12.2.12.36v1.49c0 .15-.04.27-.12.35-.07.07-.18.11-.33.11h-1.52Z",
    )),
    previous: Some(VectorIcon {
        view: [32.0, 28.0],
        origin: [0.0, 0.0],
        d: APPLE_MUSIC_NEXT_D,
        flip: true,
        stroke: 0.0,
    }),
    next: Some(VectorIcon::filled([32.0, 28.0], APPLE_MUSIC_NEXT_D)),
    up_next: Some(VectorIcon::filled([18.0, 18.0], APPLE_MUSIC_UP_NEXT_D)),
    music_note: Some(VectorIcon::filled(
        [24.0, 24.0],
        "M9.732 19.241c1.077 0 2.688-.79 2.688-2.922V9.617c0-.388.074-.469.418-.542l3.347-.732a.48.48 0 0 0 .403-.484V5.105c0-.388-.315-.637-.689-.563l-3.764.82c-.47.102-.725.359-.725.769l.014 8.144c.037.36-.132.594-.454.66l-1.164.241c-1.465.308-2.154 1.055-2.154 2.16 0 1.122.864 1.905 2.08 1.905z",
    )),
};

const BETTER_YTM_ICONS: PresetIconSet = PresetIconSet {
    up_next: Some(VectorIcon::filled([18.0, 18.0], APPLE_MUSIC_UP_NEXT_D)),
    ..PresetIconSet::NONE
};

const SPICY_ICONS: PresetIconSet = PresetIconSet {
    up_next: Some(VectorIcon::filled(
        [24.0, 24.0],
        "M3 6.2a.9.9 0 0 1 1.38-.76l3.4 2.13a.9.9 0 0 1 0 1.52l-3.4 2.13A.9.9 0 0 1 3 10.46V6.2Zm8.5 1.1a1 1 0 0 1 1-1h7.5a1 1 0 1 1 0 2h-7.5a1 1 0 0 1-1-1Zm0 5.2a1 1 0 0 1 1-1h7.5a1 1 0 1 1 0 2h-7.5a1 1 0 0 1-1-1Zm-7.5 5.2a1 1 0 0 1 1-1h15a1 1 0 1 1 0 2H5a1 1 0 0 1-1-1Z",
    )),
    ..PresetIconSet::NONE
};

const CLARITY_ICONS: PresetIconSet = PresetIconSet {
    up_next: Some(VectorIcon::filled(
        [24.0, 24.0],
        "M15 6H3v2h12V6zm0 4H3v2h12v-2zM3 16h8v-2H3v2zM17 6v8.18c-.31-.11-.65-.18-1-.18-1.66 0-3 1.34-3 3s1.34 3 3 3 3-1.34 3-3V8h3V6h-5z",
    )),
    music_note: Some(VectorIcon::filled(
        [24.0, 24.0],
        "M12 3v10.55c-.59-.34-1.27-.55-2-.55-2.21 0-4 1.79-4 4s1.79 4 4 4 4-1.79 4-4V7h4V3h-6z",
    )),
    ..PresetIconSet::NONE
};

/// Exactly 5 layout-distinct Classic presets. Removed ids stay loadable through serde aliases
/// and migrate gracefully to `BetterYtm`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PresetId {
    #[serde(
        alias = "apple-music-v3",
        alias = "appletify",
        alias = "apple-music",
        alias = "darky"
    )]
    AppleMusicRefine,
    #[default]
    #[serde(
        alias = "wolfthee-theme-bytm",
        alias = "ytm-rs",
        alias = "classic",
        alias = "lucid",
        alias = "glassy-blur",
        alias = "spinning-record",
        alias = "minimal"
    )]
    BetterYtm,
    #[serde(alias = "spicy-for-ytm")]
    Spicy,
    #[serde(alias = "clarity-theme", alias = "modern-player")]
    Clarity,
    Fluent,
}

impl PresetId {
    pub const ALL: [PresetId; 5] = [
        PresetId::AppleMusicRefine,
        PresetId::BetterYtm,
        PresetId::Spicy,
        PresetId::Clarity,
        PresetId::Fluent,
    ];

    #[cfg_attr(not(test), allow(dead_code))]
    pub const fn id_str(self) -> &'static str {
        match self {
            Self::AppleMusicRefine => "apple-music-refine",
            Self::BetterYtm => "better-ytm",
            Self::Spicy => "spicy",
            Self::Clarity => "clarity",
            Self::Fluent => "fluent",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::AppleMusicRefine => "Apple Music Refine",
            Self::BetterYtm => "Better-YTM",
            Self::Spicy => "Spicy",
            Self::Clarity => "Clarity",
            Self::Fluent => "Fluent",
        }
    }

    pub const fn blurb(self) -> &'static str {
        match self {
            Self::AppleMusicRefine => "Viên thuốc nổi 60px có bóng, bài hát ở giữa, Đang phát gọn với tiêu đề không viền.",
            Self::BetterYtm => "Thanh nổi 90px bo nhẹ, bìa trái 60px, tiến trình ngắn đặt giữa.",
            Self::Spicy => "Kính mờ 84px, nền bìa bão hòa, Đang phát tiêu đề lớn ở giữa.",
            Self::Clarity => "Kính tối sâu sắc, nhấn xanh Spotify, đĩa than nhỏ xoay cạnh bìa.",
            Self::Fluent => "Lấy màu hệ thống Windows, chỉ báo thanh bên dạng vạch.",
        }
    }

    pub const fn spec(self) -> ClassicPreset {
        match self {
            Self::AppleMusicRefine => ClassicPreset {
                id: Self::AppleMusicRefine,
                accent: AccentMode::Fixed(YTM_IDLE_ACCENT),
                solid_dark: Color32::BLACK,
                player_bar_floating: true,
                bar_height: 60.0,
                bar_radius: 50,
                bar_max_px: Some(1200.0),
                bar_margin: [14.0, 20.0],
                bar_shadow: Some([10.0, 40.0, 0.50]),
                bar_color: Some(Color32::from_rgb(0x1E, 0x1E, 0x1E)),
                bar_alpha: 0.85,
                bar_np_alpha: Some(0.85),
                top_bar_glass: Some(GlassSpec {
                    blur_px: 10.0,
                    saturate: 2.0,
                    contrast: 1.0,
                }),
                bar_glass: Some(GlassSpec {
                    blur_px: 25.0,
                    saturate: 1.5,
                    contrast: 1.0,
                }),
                menu_color: Some(Color32::from_rgb(0x0A, 0x0A, 0x0A)),
                bar_layout: BarLayout::SongMiddle,
                progress_placement: ProgressPlacement::BottomEdge,
                progress_px: 3.0,
                progress_inset: 60.0,
                progress_color: Some(Color32::WHITE),
                play_button: PlayButtonStyle::Bare,
                play_scale: 1.1,
                accent_toggles: true,
                sidebar: SidebarStyle::Glass,
                nav_radius: 6,
                cover_radius: 20,
                page_bg: PageBg::Static,
                bg_saturation: 1.6,
                page_saturation: Some(0.5),
                page_cover_alpha: 0.45,
                page_contrast: 1.3,
                page_scale: 1.6,
                page_luma_floor: crate::ui::classic::backdrop::STATIC_LUMA_FLOOR,
                page_drift_glows: false,
                page_dim: 0.55,
                np_dim: 0.57,
                under_top: true,
                page_top_inset: 72.0,
                search_capsule: Some([0.88, 27.0]),
                search_capsule_px: 1400.0,
                search_max_px: 720.0,
                search_alpha: Some(0.0),
                search_border_alpha: 0.0,
                search_radius: 100,
                title_px: 25.0,
                artist_alpha: Some(0.75),
                all_bold: true,
                row_look: RowLook {
                    height: 56.0,
                    radius: 8,
                    hover_alpha: 0.09,
                    current_alpha: 0.06,
                    current_bar_px: 0.0,
                    hover_scale: 1.0,
                    accent_playing_title: true,
                    image_dim: 0.5,
                },
                card_look: CardLook {
                    image_outline: 0.15,
                    ..CardLook::BASE
                },
                nav_item: NavItemLook {
                    hover_alpha: 0.08,
                    ..NavItemLook::BASE
                },
                menu_look: MenuLook {
                    hover_alpha: 0.12,
                    item_slide: 0.0,
                },
                queue_look: QueueLook {
                    thumb_radius: 5,
                    ..QueueLook::BASE
                },
                crossfade_secs: BACKDROP_CROSSFADE_SECS,
                font: UiFontFamily::Inter,
                icons: APPLE_MUSIC_ICONS,
                ..ClassicPreset::base(Self::AppleMusicRefine)
            },
            Self::BetterYtm => ClassicPreset {
                id: Self::BetterYtm,
                np_dim: 1.0,
                bg_saturation: 1.1,
                accent: AccentMode::Fixed(Color32::WHITE),
                solid_dark: Color32::from_rgb(0x03, 0x03, 0x03),
                player_bar_floating: true,
                bar_height: 90.0,
                bar_radius: 6,
                bar_margin: [16.0, 8.0],
                bar_color: Some(Color32::from_rgb(0x05, 0x05, 0x05)),
                bar_alpha: 0.70,
                bar_np_alpha: Some(0.2),
                bar_glass: Some(GlassSpec {
                    blur_px: 16.0,
                    saturate: 1.0,
                    contrast: 1.0,
                }),
                bar_np_no_edge: true,
                bar_border: true,
                top_bar_solid: true,
                search_alpha: Some(0.10),
                search_radius: 6,
                menu_color: Some(Color32::from_rgb(0x10, 0x10, 0x10)),
                page_bg: PageBg::Solid,
                title_align: TitleAlign::Center,
                bar_layout: BarLayout::SongLeft,
                progress_placement: ProgressPlacement::AboveTransport,
                progress_px: 5.0,
                progress_color: Some(Color32::WHITE),
                inline_progress_frac: 0.20,
                sidebar: SidebarStyle::Solid,
                nav_style: NavStyle::Inverse,
                sidebar_border: 0.10,
                nav_radius: 6,
                cover_radius: 6,
                card_radius: 6,
                thumb_radius: 6,
                row_radius: 6,
                cover_controls: true,
                cover_buttons: [42.0, 0.5, 1.2],
                cover_play_bare: true,
                row_look: RowLook {
                    height: 64.0,
                    radius: 6,
                    hover_alpha: 0.10,
                    current_alpha: 0.10,
                    current_bar_px: 4.0,
                    hover_scale: 1.02,
                    accent_playing_title: false,
                    image_dim: 0.5,
                },
                card_look: CardLook {
                    image_zoom: 0.04,
                    image_dim: 0.50,
                    hover_bg_alpha: 0.0,
                    play_style: CardPlayStyle::CircleWhiteBlack,
                    ..CardLook::BASE
                },
                nav_item: NavItemLook {
                    hover_alpha: 0.10,
                    slide_px: 4.0,
                    ..NavItemLook::BASE
                },
                controls: ControlsLook {
                    play_hover_scale: 1.10,
                    cover_play_hover: 1.20,
                    ..ControlsLook::BASE
                },
                queue_look: QueueLook {
                    radius: 6,
                    thumb_radius: 6,
                    side_pad: 12.0,
                    surface_alpha: 0.86,
                },
                button_fill: [0.05, 0.05],
                crossfade_secs: BACKDROP_CROSSFADE_SECS,
                font: UiFontFamily::Inter,
                icons: BETTER_YTM_ICONS,
                ..ClassicPreset::base(Self::BetterYtm)
            },
            Self::Spicy => ClassicPreset {
                id: Self::Spicy,
                accent: AccentMode::Fixed(Color32::WHITE),
                solid_dark: Color32::from_rgb(0x0C, 0x0A, 0x0E),
                bar_height: 84.0,
                bar_alpha: 0.35,
                bar_border: true,
                bar_border_alpha: Some(0.08),
                top_bar_band: Some([0.35, 64.0]),
                top_bar_glass: Some(GlassSpec {
                    blur_px: 18.0,
                    saturate: 1.6,
                    contrast: 1.0,
                }),
                bar_glass: Some(GlassSpec {
                    blur_px: 18.0,
                    saturate: 1.6,
                    contrast: 1.0,
                }),
                cover_controls: true,
                cover_progress: true,
                cover_buttons: [46.0, 0.0, 1.1],
                cover_play_px: 90.0,
                cover_play_bare: true,
                progress_color: Some(Color32::WHITE),
                progress_track_alpha: 0.20,
                progress_alpha: 0.85,
                sidebar: SidebarStyle::Glass,
                sidebar_alpha: Some(0.35),
                bg_saturation: 3.0,
                page_dim: 0.65,
                np_dim: 0.65,
                title_align: TitleAlign::Center,
                title_px: 33.0,
                title_bold: true,
                heading_px: 26.0,
                heading_weight: FontWeight::ExtraBold,
                heading_tracking_em: -0.02,
                strap_alpha: 0.6,
                artist_px: 23.0,
                artist_alpha: Some(0.70),
                bar_byline_alpha: Some(0.70),
                card_radius: 10,
                thumb_radius: 10,
                cover_radius: 12,
                row_look: RowLook {
                    hover_alpha: 0.09,
                    ..RowLook::BASE
                },
                card_look: CardLook {
                    hover_scale: 1.03,
                    hover_shadow: Some([6.0, 16.0, 0.30]),
                    image_dim: 0.50,
                    hover_bg_alpha: 0.0,
                    play_style: CardPlayStyle::BareCenter,
                    play_glyph_px: 24.0,
                    shadow_rest: true,
                    subtitle_alpha: 0.75,
                    ..CardLook::BASE
                },
                nav_item: NavItemLook {
                    hover_alpha: 0.08,
                    ..NavItemLook::BASE
                },
                controls: ControlsLook {
                    hover_scale: 1.08,
                    play_hover_scale: 1.08,
                    like_hover_scale: 1.28,
                    ..ControlsLook::BASE
                },
                menu_look: MenuLook {
                    hover_alpha: 0.10,
                    item_slide: 4.0,
                },
                queue_look: QueueLook {
                    radius: 12,
                    thumb_radius: 7,
                    surface_alpha: 0.0,
                    ..QueueLook::BASE
                },
                crossfade_secs: BACKDROP_CROSSFADE_SECS,
                font: UiFontFamily::Inter,
                icons: SPICY_ICONS,
                ..ClassicPreset::base(Self::Spicy)
            },
            Self::Clarity => ClassicPreset {
                id: Self::Clarity,
                accent: AccentMode::Fixed(Color32::from_rgb(0x1D, 0xB9, 0x54)),
                solid_dark: Color32::from_rgb(0x0C, 0x0A, 0x0E),
                solid_light: Some(Color32::from_rgb(0xF6, 0xF4, 0xF8)),
                text_dim_dark: Some(Color32::from_rgb(0xB3, 0xB3, 0xB3)),
                player_bar_floating: true,
                bar_height: 92.0,
                bar_radius: 20,
                bar_margin: [16.0, 5.0],
                bar_pad: Some([22.0, 8.0]),
                bar_shadow: Some([12.0, 40.0, 0.45]),
                bar_border_alpha: Some(0.08),
                bar_light_alpha: Some(0.92),
                page_bg: PageBg::Solid,
                bg_saturation: 1.5,
                page_drift_glows: false,
                np_dim: 0.25,
                under_top: true,
                bar_color: Some(Color32::from_rgb(0x0E, 0x0E, 0x12)),
                bar_alpha: 0.86,
                top_bar_glass: Some(GlassSpec {
                    blur_px: 10.0,
                    saturate: 1.0,
                    contrast: 1.0,
                }),
                bar_glass: Some(GlassSpec {
                    blur_px: 28.0,
                    saturate: 1.5,
                    contrast: 1.0,
                }),
                search_glass: Some(GlassSpec {
                    blur_px: 24.0,
                    saturate: 1.0,
                    contrast: 1.0,
                }),
                search_drop_glass: Some(GlassSpec {
                    blur_px: 24.0,
                    saturate: 1.5,
                    contrast: 1.0,
                }),
                menu_color: Some(Color32::from_rgb(0x0E, 0x0E, 0x12)),
                panel_radius: 20,
                menu_radius: 14,
                menu_border_alpha: 0.08,
                bar_layout: BarLayout::Standard,
                progress_placement: ProgressPlacement::BottomEdge,
                progress_px: 4.0,
                progress_color: Some(Color32::WHITE),
                progress_track_alpha: 0.14,
                progress_alpha: 0.96,
                progress_thumb: true,
                progress_thumb_px: 5.0,
                play_button: PlayButtonStyle::Bare,
                transport_gap: Some(0.85),
                time_at: TimeAt::UnderTransport,
                time_alpha: Some(0.65),
                thumb_px: Some(56.0),
                thumb_radius: 4,
                bar_title_px: 14.0,
                bar_byline_px: 12.0,
                bar_byline_alpha: Some(0.70),
                disc_secs: Some(10.0),
                disc_slide_secs: 0.7,
                sidebar: SidebarStyle::Glass,
                sidebar_alpha: Some(0.55),
                search_max_px: 700.0,
                search_alpha: Some(0.55),
                search_border_alpha: 0.08,
                search_color: Some(Color32::from_rgb(0x0E, 0x0E, 0x12)),
                search_drop_alpha: Some(0.55),
                cover_radius: 20,
                row_look: RowLook {
                    hover_alpha: 0.08,
                    accent_playing_title: true,
                    ..RowLook::BASE
                },
                card_look: CardLook::BASE,
                nav_item: NavItemLook {
                    hover_alpha: 0.12,
                    selected_alpha: 0.10,
                    slide_px: 0.0,
                },
                controls: ControlsLook {
                    volume_on_hover: true,
                    ..ControlsLook::BASE
                },
                menu_look: MenuLook {
                    hover_alpha: 0.12,
                    item_slide: 0.0,
                },
                queue_look: QueueLook {
                    radius: 20,
                    ..QueueLook::BASE
                },
                crossfade_secs: BACKDROP_CROSSFADE_SECS,
                font: UiFontFamily::Inter,
                icons: CLARITY_ICONS,
                ..ClassicPreset::base(Self::Clarity)
            },
            Self::Fluent => ClassicPreset {
                id: Self::Fluent,
                np_dim: 0.6,
                page_dim: 0.35,
                bg_saturation: 1.2,
                accent: AccentMode::System,
                solid_dark: Color32::from_rgb(0x20, 0x20, 0x20),
                solid_light: Some(Color32::from_rgb(0xF3, 0xF3, 0xF3)),
                text_dim_dark: Some(Color32::from_rgb(0xC5, 0xC5, 0xC5)),
                menu_color: Some(Color32::from_rgb(0x2C, 0x2C, 0x2C)),
                page_bg: PageBg::Solid,
                top_bar_solid: true,
                search_alpha: Some(0.06),
                search_border_alpha: 0.07,
                search_radius: 16,
                title_px: 28.0,
                heading_px: 20.0,
                heading_weight: FontWeight::SemiBold,
                artist_px: 14.0,
                bar_height: 80.0,
                bar_alpha: 0.0,
                bar_border: true,
                progress_px: 4.0,
                progress_thumb_px: 10.0,
                progress_thumb_color: Some(Color32::from_rgb(0x45, 0x45, 0x45)),
                progress_thumb_dot_frac: 0.6,
                sidebar: SidebarStyle::Transparent,
                nav_style: NavStyle::LeftBar,
                nav_radius: 4,
                accent_controls_default: true,
                panel_radius: 8,
                menu_radius: 8,
                menu_border_alpha: 0.08,
                sheet: Some([0.05, 8.0]),
                chip_accent: true,
                card_radius: 8,
                chip_radius: 4,
                thumb_radius: 4,
                cover_radius: 8,
                row_radius: 4,
                row_look: RowLook {
                    height: 56.0,
                    radius: 4,
                    hover_alpha: 0.06,
                    current_alpha: 0.06,
                    current_bar_px: 3.0,
                    hover_scale: 1.0,
                    accent_playing_title: false,
                    image_dim: 0.5,
                },
                nav_item: NavItemLook {
                    hover_alpha: 0.06,
                    selected_alpha: 0.06,
                    ..NavItemLook::BASE
                },
                card_fill: 0.05,
                card_stroke: 0.07,
                card_look: CardLook {
                    hover_bg_alpha: 0.06,
                    ..CardLook::BASE
                },
                crossfade_secs: BACKDROP_CROSSFADE_SECS,
                font: UiFontFamily::SegoeUi,
                ..ClassicPreset::base(Self::Fluent)
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccentMode {
    Cover,
    Fixed(Color32),
    System,
}

/// Main-page backdrop policy (`ytm-rs` `page_bg`): `Same`/`Static` paint the blurred cover, `Solid` a flat surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PageBg {
    #[default]
    Same,
    Static,
    Solid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TitleAlign {
    #[default]
    Left,
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BarLayout {
    #[default]
    Standard,
    SongMiddle,
    SongLeft,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProgressPlacement {
    #[default]
    TopEdge,
    BottomEdge,
    AboveTransport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayButtonStyle {
    #[default]
    Filled,
    Bare,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimeAt {
    #[default]
    Right,
    UnderTransport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarStyle {
    #[default]
    Glass,
    Transparent,
    Solid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavStyle {
    #[default]
    Pill,
    Inverse,
    LeftBar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeMode {
    System,
    Light,
    #[default]
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AccentSource {
    Cover,
    #[default]
    Preset,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClassicPreset {
    pub id: PresetId,
    pub accent: AccentMode,
    pub solid_dark: Color32,
    pub solid_light: Option<Color32>,
    pub text_dim_dark: Option<Color32>,
    pub ambient_cover_sync: bool,
    pub bar_height: f32,
    pub bar_radius: u8,
    pub bar_alpha: f32,
    pub bar_light_alpha: Option<f32>,
    pub bar_color: Option<Color32>,
    pub bar_np_alpha: Option<f32>,
    pub top_bar_glass: Option<GlassSpec>,
    pub top_bar_solid: bool,
    pub bar_glass: Option<GlassSpec>,
    pub search_glass: Option<GlassSpec>,
    pub search_drop_glass: Option<GlassSpec>,
    pub menu_color: Option<Color32>,
    pub bar_layout: BarLayout,
    pub bar_border: bool,
    pub bar_border_alpha: Option<f32>,
    pub player_bar_floating: bool,
    pub bar_max_px: Option<f32>,
    pub bar_margin: [f32; 2],
    pub bar_pad: Option<[f32; 2]>,
    pub bar_shadow: Option<[f32; 3]>,
    pub bar_np_no_edge: bool,
    pub sidebar_alpha: Option<f32>,
    pub page_bg: PageBg,
    pub bg_saturation: f32,
    pub page_saturation: Option<f32>,
    pub page_cover_alpha: f32,
    pub page_contrast: f32,
    pub page_scale: f32,
    pub page_luma_floor: f32,
    pub page_drift_glows: bool,
    pub page_dim: f32,
    pub np_dim: f32,
    pub under_top: bool,
    pub page_top_inset: f32,
    pub top_bar_band: Option<[f32; 2]>,
    pub search_capsule: Option<[f32; 2]>,
    pub search_capsule_px: f32,
    pub search_max_px: f32,
    pub search_alpha: Option<f32>,
    pub search_color: Option<Color32>,
    pub search_drop_alpha: Option<f32>,
    pub cover_controls: bool,
    pub cover_progress: bool,
    pub cover_buttons: [f32; 3],
    pub cover_play_px: f32,
    pub cover_play_bare: bool,
    pub cover_hover_dim: f32,
    pub crossfade_secs: f32,
    pub title_align: TitleAlign,
    pub title_px: f32,
    pub title_bold: bool,
    /// Home / shelf section heading size, weight, tracking, and strapline opacity (`ytm-rs` `preset.rs:1435,1944`).
    pub heading_px: f32,
    pub heading_weight: FontWeight,
    pub heading_tracking_em: f32,
    pub strap_alpha: f32,
    pub all_bold: bool,
    pub artist_px: f32,
    pub artist_alpha: Option<f32>,
    pub progress_placement: ProgressPlacement,
    pub progress_px: f32,
    pub progress_inset: f32,
    pub inline_progress_frac: f32,
    pub progress_color: Option<Color32>,
    pub progress_track_alpha: f32,
    pub progress_alpha: f32,
    pub progress_thumb: bool,
    pub progress_thumb_px: f32,
    /// Ring fill behind the seek dot (`chrome.progress_thumb_color`).
    pub progress_thumb_color: Option<Color32>,
    /// Inner accent dot radius fraction (`chrome.progress_thumb_dot_frac`, `0.0` = none).
    pub progress_thumb_dot_frac: f32,
    /// Layered sheet fill alpha and top-left corner radius (`app.sheet`).
    pub sheet: Option<[f32; 2]>,
    /// Selected filter/tab chips use the active accent fill (`app.chip == "accent"`).
    pub chip_accent: bool,
    /// Secondary pill button fill & hover increment (`app.controls.button_fill`, `button_hover`).
    pub button_fill: [f32; 2],
    pub play_button: PlayButtonStyle,
    pub play_scale: f32,
    pub transport_gap: Option<f32>,
    pub time_at: TimeAt,
    pub time_alpha: Option<f32>,
    pub thumb_px: Option<f32>,
    pub bar_title_px: f32,
    pub bar_byline_px: f32,
    pub bar_byline_alpha: Option<f32>,
    pub accent_toggles: bool,
    pub sidebar: SidebarStyle,
    pub nav_style: NavStyle,
    /// Alpha of the 1px ink divider on the sidebar's right edge (`0.0` = none).
    pub sidebar_border: f32,
    pub nav_radius: u8,
    pub accent_controls_default: bool,
    pub disc_secs: Option<f32>,
    pub disc_slide_secs: f32,
    pub cover_radius: u8,
    pub card_radius: u8,
    pub thumb_radius: u8,
    pub panel_radius: u8,
    pub menu_radius: u8,
    pub menu_border_alpha: f32,
    pub search_radius: u8,
    pub search_border_alpha: f32,
    pub row_radius: u8,
    pub row_look: RowLook,
    pub card_fill: f32,
    pub card_stroke: f32,
    pub card_look: CardLook,
    pub nav_item: NavItemLook,
    pub controls: ControlsLook,
    pub menu_look: MenuLook,
    pub queue_look: QueueLook,
    pub chip_radius: u8,
    pub chip_height: f32,
    pub scrollbar_width: f32,
    pub font: UiFontFamily,
    pub icons: PresetIconSet,
}

/// Derives a crisp Light Mode background color from a preset's dark surface (`243 + c * 9 / 255`).
pub const fn derived_light(dark: Color32) -> Color32 {
    const fn ch(c: u8) -> u8 {
        (243 + (c as u32 * 9 / 255)) as u8
    }
    Color32::from_rgb(ch(dark.r()), ch(dark.g()), ch(dark.b()))
}

impl ClassicPreset {
    pub const fn resolved_solid_light(&self) -> Color32 {
        match self.solid_light {
            Some(c) => c,
            None => derived_light(self.solid_dark),
        }
    }

    pub const fn cover_on_pages(&self, flat_bg: bool) -> bool {
        !flat_bg && !matches!(self.page_bg, PageBg::Solid)
    }

    pub const fn resolved_page_saturation(&self) -> f32 {
        match self.page_saturation {
            Some(s) => s,
            None => self.bg_saturation,
        }
    }

    pub const fn preset_idle_accent(&self, sys_accent: Color32) -> Color32 {
        match self.accent {
            AccentMode::Cover => YTM_IDLE_ACCENT,
            AccentMode::Fixed(c) => c,
            AccentMode::System => sys_accent,
        }
    }

    const fn base(id: PresetId) -> Self {
        Self {
            id,
            accent: AccentMode::Cover,
            solid_dark: Color32::from_rgb(0x0C, 0x0A, 0x0E),
            solid_light: None,
            text_dim_dark: None,
            ambient_cover_sync: true,
            bar_height: 86.0,
            bar_radius: 18,
            bar_alpha: 0.55,
            bar_light_alpha: None,
            bar_color: None,
            bar_np_alpha: None,
            top_bar_glass: None,
            top_bar_solid: false,
            bar_glass: None,
            search_glass: None,
            search_drop_glass: None,
            menu_color: None,
            bar_layout: BarLayout::Standard,
            bar_border: false,
            bar_border_alpha: None,
            player_bar_floating: false,
            bar_max_px: None,
            bar_margin: [0.0, 0.0],
            bar_pad: None,
            bar_shadow: Some([0.0, 24.0, 0.45]),
            bar_np_no_edge: false,
            sidebar_alpha: None,
            page_bg: PageBg::Same,
            bg_saturation: 1.5,
            page_saturation: None,
            page_cover_alpha: 1.0,
            page_contrast: 1.0,
            page_scale: 1.0,
            page_luma_floor: 0.0,
            page_drift_glows: true,
            page_dim: 0.72,
            np_dim: 0.62,
            under_top: false,
            page_top_inset: 68.0,
            top_bar_band: None,
            search_capsule: None,
            search_capsule_px: 0.0,
            search_max_px: 520.0,
            search_alpha: None,
            search_color: None,
            search_drop_alpha: None,
            cover_controls: false,
            cover_progress: false,
            cover_buttons: [42.0, 0.5, 1.2],
            cover_play_px: 84.0,
            cover_play_bare: false,
            cover_hover_dim: 0.42,
            crossfade_secs: BACKDROP_CROSSFADE_SECS,
            title_align: TitleAlign::Left,
            title_px: 26.0,
            title_bold: false,
            heading_px: 24.0,
            heading_weight: FontWeight::Bold,
            heading_tracking_em: 0.0,
            strap_alpha: 1.0,
            all_bold: false,
            artist_px: 16.0,
            artist_alpha: None,
            progress_placement: ProgressPlacement::TopEdge,
            progress_px: 3.0,
            progress_inset: 0.0,
            inline_progress_frac: 0.44,
            progress_color: None,
            progress_track_alpha: 0.15,
            progress_alpha: 1.0,
            progress_thumb: true,
            progress_thumb_px: 6.2,
            progress_thumb_color: None,
            progress_thumb_dot_frac: 0.0,
            sheet: None,
            chip_accent: false,
            button_fill: [0.10, 0.08],
            play_button: PlayButtonStyle::Filled,
            play_scale: 1.0,
            transport_gap: None,
            time_at: TimeAt::Right,
            time_alpha: None,
            thumb_px: None,
            bar_title_px: 13.5,
            bar_byline_px: 12.0,
            bar_byline_alpha: None,
            accent_toggles: false,
            sidebar: SidebarStyle::Glass,
            nav_style: NavStyle::Pill,
            sidebar_border: 0.0,
            nav_radius: 10,
            accent_controls_default: false,
            disc_secs: None,
            disc_slide_secs: 0.0,
            cover_radius: 12,
            card_radius: 8,
            thumb_radius: 5,
            panel_radius: 12,
            menu_radius: 12,
            menu_border_alpha: 0.0,
            search_radius: 21,
            search_border_alpha: 0.0,
            row_radius: 14,
            row_look: RowLook::BASE,
            card_fill: 0.0,
            card_stroke: 0.0,
            card_look: CardLook::BASE,
            nav_item: NavItemLook::BASE,
            controls: ControlsLook::BASE,
            menu_look: MenuLook::BASE,
            queue_look: QueueLook::BASE,
            chip_radius: 16,
            chip_height: 32.0,
            scrollbar_width: 11.0,
            font: UiFontFamily::Inter,
            icons: PresetIconSet::NONE,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    pub theme_family: ThemeFamily,
    pub preset: PresetId,
    pub theme_mode: ThemeMode,
    pub accent_source: AccentSource,
    pub custom_accent: [u8; 3],
    pub accent_controls: bool,
    pub classic_titlebar: bool,
    pub centered_search_bar: bool,
    pub smooth_scroll: bool,
    pub seek_knob_always: bool,
    pub anim_bg: bool,
    pub bg_speed: f32,
    pub bg_brightness: f32,
    pub flat_bg: bool,
    pub flat_color: Option<[u8; 3]>,
    pub sync_page_bg: bool,
    pub glass_on: bool,
    pub dim_bright: bool,
    pub font_choice: FontChoice,
    pub ui_zoom: f32,
    pub anim_speed: f32,
    #[serde(default = "default_queue_drawer_width")]
    pub queue_drawer_width: f32,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            theme_family: ThemeFamily::Classic,
            preset: PresetId::BetterYtm,
            theme_mode: ThemeMode::Dark,
            accent_source: AccentSource::Preset,
            custom_accent: [0xFF, 0x30, 0x48],
            accent_controls: false,
            classic_titlebar: false,
            centered_search_bar: false,
            smooth_scroll: true,
            seek_knob_always: false,
            anim_bg: false,
            bg_speed: 1.0,
            bg_brightness: 1.0,
            flat_bg: false,
            flat_color: None,
            sync_page_bg: false,
            glass_on: true,
            dim_bright: true,
            font_choice: FontChoice::Preset,
            ui_zoom: 1.0,
            anim_speed: 1.0,
            queue_drawer_width: QUEUE_DRAWER_DEFAULT_W,
        }
    }
}

impl AppearanceConfig {
    pub fn sanitize(&mut self) {
        // Wave 4B-4 only ships Classic; future families fall back safely until implemented.
        if !self.theme_family.is_available() {
            self.theme_family = ThemeFamily::Classic;
        }
        if !self.bg_speed.is_finite() {
            self.bg_speed = 1.0;
        }
        self.bg_speed = self.bg_speed.clamp(0.0, 2.0);

        if !self.bg_brightness.is_finite() {
            self.bg_brightness = 1.0;
        }
        self.bg_brightness = self.bg_brightness.clamp(0.2, 1.5);

        if !self.ui_zoom.is_finite() {
            self.ui_zoom = 1.0;
        }
        self.ui_zoom = self.ui_zoom.clamp(0.8, 1.5);

        if !self.anim_speed.is_finite() {
            self.anim_speed = 1.0;
        }
        self.anim_speed = self.anim_speed.clamp(0.0, 2.0);

        if !self.queue_drawer_width.is_finite() {
            self.queue_drawer_width = QUEUE_DRAWER_DEFAULT_W;
        }
        self.queue_drawer_width = self
            .queue_drawer_width
            .clamp(QUEUE_DRAWER_MIN_W, QUEUE_DRAWER_MAX_W);
    }

    pub fn resolved_font(&self) -> UiFontFamily {
        match self.font_choice {
            FontChoice::Preset => self.preset.spec().font,
            FontChoice::Inter => UiFontFamily::Inter,
            FontChoice::SegoeUi => UiFontFamily::SegoeUi,
        }
    }

    pub fn custom_accent_color(&self) -> Color32 {
        Color32::from_rgb(
            self.custom_accent[0],
            self.custom_accent[1],
            self.custom_accent[2],
        )
    }

    pub fn flat_color32(&self) -> Option<Color32> {
        self.flat_color
            .map(|rgb| Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
    }

    pub fn load(path: &Path) -> Self {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let mut cfg: Self = serde_json::from_str(&raw).unwrap_or_default();
        cfg.sanitize();
        cfg
    }

    pub fn save(&self, path: &Path) {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut copy = self.clone();
        copy.sanitize();
        if let Ok(json) = serde_json::to_string_pretty(&copy) {
            let _ = std::fs::write(path, json);
        }
    }
}

pub fn resolve_config_path() -> PathBuf {
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let trimmed = local_app_data.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("bong").join("config.json");
        }
    }
    PathBuf::from("bong_config.json")
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BgAnimGuardInput {
    pub anim_bg: bool,
    pub flat_bg: bool,
    pub ambient_cover_sync: bool,
    pub bg_speed: f32,
    pub is_playing: bool,
    pub has_track: bool,
    pub window_visible: bool,
    pub window_minimized: bool,
}

/// Power guard for ambient Mesh Drift background animation.
pub fn should_animate_bg(input: BgAnimGuardInput) -> bool {
    input.anim_bg
        && !input.flat_bg
        && input.ambient_cover_sync
        && input.bg_speed > 0.0
        && input.is_playing
        && input.has_track
        && input.window_visible
        && !input.window_minimized
}

/// Power guard for the Clarity mini vinyl disc: spins only while playing and the window is shown.
pub fn should_spin_disc(
    disc_secs: Option<f32>,
    is_playing: bool,
    has_track: bool,
    window_visible: bool,
    window_minimized: bool,
) -> bool {
    disc_secs.is_some() && is_playing && has_track && window_visible && !window_minimized
}

#[cfg(windows)]
fn read_hkcu_dword(subkey: &str, value_name: &str) -> Option<u32> {
    use core::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::PCWSTR;

    let subkey_w: Vec<u16> = std::ffi::OsStr::new(subkey)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let value_w: Vec<u16> = std::ffi::OsStr::new(value_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    // SAFETY: Null-terminated UTF-16 registry paths and stack DWORD buffer with exact byte size.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            PCWSTR(value_w.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut data).cast::<c_void>()),
            Some(&raw mut size),
        )
    };
    if status.is_ok() { Some(data) } else { None }
}

/// Resolves Windows DWM accent from `AccentColor` (0xAABBGGRR) then `ColorizationColor` (0xAARRGGBB).
pub fn accent_from_dwm(accent_abgr: Option<u32>, colorization_argb: Option<u32>) -> Color32 {
    if let Some(abgr) = accent_abgr {
        let r = (abgr & 0xFF) as u8;
        let g = ((abgr >> 8) & 0xFF) as u8;
        let b = ((abgr >> 16) & 0xFF) as u8;
        return Color32::from_rgb(r, g, b);
    }
    if let Some(argb) = colorization_argb {
        let r = ((argb >> 16) & 0xFF) as u8;
        let g = ((argb >> 8) & 0xFF) as u8;
        let b = (argb & 0xFF) as u8;
        return Color32::from_rgb(r, g, b);
    }
    FLUENT_FALLBACK_ACCENT
}

/// Reads Windows DWM accent color (`HKCU\Software\Microsoft\Windows\DWM\AccentColor` then `ColorizationColor`),
/// falling back safely to Fluent Sky `#60CDFF`.
pub fn read_windows_accent_color() -> Color32 {
    #[cfg(windows)]
    {
        const DWM: &str = r"Software\Microsoft\Windows\DWM";
        accent_from_dwm(
            read_hkcu_dword(DWM, "AccentColor"),
            read_hkcu_dword(DWM, "ColorizationColor"),
        )
    }
    #[cfg(not(windows))]
    {
        FLUENT_FALLBACK_ACCENT
    }
}

/// Reads Windows app light/dark preference (`AppsUseLightTheme`), defaulting to `false` (Dark).
pub fn read_windows_apps_use_light_theme() -> bool {
    #[cfg(windows)]
    if let Some(val) = read_hkcu_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    ) {
        return val != 0;
    }
    false
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn classic_presets_are_exactly_five_unique_and_match_ytm_rs_defaults() {
        assert_eq!(PresetId::ALL.len(), 5);
        let want = [
            "apple-music-refine",
            "better-ytm",
            "spicy",
            "clarity",
            "fluent",
        ];
        let got: Vec<&str> = PresetId::ALL.iter().map(|p| p.id_str()).collect();
        assert_eq!(got, want);
        let mut ids = HashSet::new();
        for id in PresetId::ALL {
            assert!(ids.insert(id.id_str()), "duplicate preset id {}", id.id_str());
            let lower = format!("{} {}", id.id_str(), id.display_name()).to_ascii_lowercase();
            assert!(!lower.contains("m3e") && !lower.contains("material"));
            let spec = id.spec();
            assert_eq!(spec.id, id);
            assert!(spec.nav_radius <= 10);
            assert_eq!(spec.crossfade_secs, 1.5);
            assert_eq!(spec.scrollbar_width, 11.0);
        }

        let legacy_orange = Color32::from_rgb(0xF2, 0x8B, 0x50);
        let legacy_brown = Color32::from_rgb(0x88, 0x6A, 0x58);
        assert!(!AppearanceConfig::default().anim_bg);
        assert_ne!(AppearanceConfig::default().custom_accent, [0xF2, 0x8B, 0x50]);
        for id in PresetId::ALL {
            let spec = id.spec();
            let idle = spec.preset_idle_accent(FLUENT_FALLBACK_ACCENT);
            assert_ne!(idle, legacy_orange);
            assert_ne!(idle, legacy_brown);
        }

        let amr = PresetId::AppleMusicRefine.spec();
        assert!(amr.player_bar_floating);
        assert!(amr.under_top);
        assert_eq!(amr.page_top_inset, 72.0);
        assert_eq!(amr.search_capsule, Some([0.88, 27.0]));
        assert_eq!(amr.search_capsule_px, 1400.0);
        assert_eq!(amr.search_max_px, 720.0);
        assert_eq!(amr.search_alpha, Some(0.0));
        assert_eq!(amr.search_border_alpha, 0.0);
        assert_eq!(amr.search_radius, 100);
        assert_eq!(amr.bar_height, 60.0);
        assert_eq!(amr.bar_layout, BarLayout::SongMiddle);
        assert_eq!(amr.progress_placement, ProgressPlacement::BottomEdge);
        assert!(amr.bar_alpha >= 0.85);
        assert_eq!(amr.progress_color, Some(Color32::WHITE));
        assert_eq!(amr.page_saturation, Some(0.5));
        assert_eq!((amr.page_dim, amr.page_contrast, amr.page_scale, amr.np_dim), (0.55, 1.3, 1.6, 0.57));
        assert_eq!((amr.bar_radius, amr.bar_height, amr.progress_inset), (50, 60.0, 60.0));
        assert_eq!(amr.page_bg, PageBg::Static);
        assert!(amr.row_look.radius <= 8);
        for other in [PresetId::BetterYtm, PresetId::Spicy, PresetId::Clarity, PresetId::Fluent] {
            let s = other.spec();
            assert_eq!((s.page_contrast, s.page_scale), (1.0, 1.0), "{other:?}");
        }
        assert_eq!(amr.page_cover_alpha, 0.45);
        assert!(!amr.page_drift_glows);
        assert!(amr.all_bold);
        assert!(amr.accent_toggles);
        assert_eq!(amr.play_button, PlayButtonStyle::Bare);
        assert_eq!(amr.play_scale, 1.1);
        assert_eq!(amr.font, UiFontFamily::Inter);
        assert!(amr.row_look.accent_playing_title);
        assert_eq!(amr.card_look.image_outline, 0.15);
        assert_eq!(amr.nav_item.hover_alpha, 0.08);
        assert_eq!(amr.menu_look.hover_alpha, 0.12);
        assert!(amr.top_bar_glass.is_some());
        assert!(amr.bar_glass.is_some());
        assert_eq!(amr.queue_look.thumb_radius, 5);
        assert_eq!(amr.accent, AccentMode::Fixed(YTM_IDLE_ACCENT));
        assert_eq!(amr.preset_idle_accent(FLUENT_FALLBACK_ACCENT), YTM_IDLE_ACCENT);

        let bytm = PresetId::BetterYtm.spec();
        assert!(bytm.player_bar_floating);
        assert_eq!(bytm.bar_height, 90.0);
        assert_eq!(bytm.bar_margin, [16.0, 8.0]);
        assert_eq!(bytm.bar_layout, BarLayout::SongLeft);
        assert_eq!(bytm.progress_placement, ProgressPlacement::AboveTransport);
        assert_eq!(bytm.nav_style, NavStyle::Inverse);
        assert_eq!(bytm.bar_alpha, 0.70);
        assert_eq!(bytm.bar_np_alpha, Some(0.2));
        assert!(bytm.bar_glass.is_some());
        assert!(bytm.cover_controls);
        assert_eq!(bytm.cover_buttons, [42.0, 0.5, 1.2]);
        assert!(bytm.cover_play_bare);
        assert_eq!(bytm.row_look.height, 64.0);
        assert_eq!(bytm.row_look.hover_alpha, 0.10);
        assert_eq!(bytm.row_look.current_alpha, 0.10);
        assert_eq!(bytm.row_look.current_bar_px, 4.0);
        assert_eq!(bytm.row_look.hover_scale, 1.02);
        assert_eq!(bytm.card_look.image_zoom, 0.04);
        assert_eq!(bytm.card_look.image_dim, 0.50);
        assert_eq!(bytm.card_look.play_style, CardPlayStyle::CircleWhiteBlack);
        assert_eq!(bytm.nav_item.slide_px, 4.0);
        assert_eq!(bytm.controls.play_hover_scale, 1.10);
        assert_eq!(bytm.controls.cover_play_hover, 1.20);
        assert_eq!(bytm.queue_look.side_pad, 12.0);
        assert!(bytm.top_bar_solid);
        assert!(bytm.top_bar_glass.is_none() && bytm.top_bar_band.is_none());
        assert_eq!(bytm.solid_dark, Color32::from_rgb(3, 3, 3));
        assert_eq!(bytm.solid_dark.a(), 255);
        assert_eq!((bytm.search_radius, bytm.search_alpha), (6, Some(0.10)));
        assert!(bytm.bar_border);
        assert_eq!((bytm.bar_radius, bytm.card_radius, bytm.row_look.radius), (6, 6, 6));
        assert_eq!(bytm.nav_item.hover_alpha, 0.10);
        assert_eq!(bytm.card_fill, 0.0);
        assert_eq!(bytm.accent, AccentMode::Fixed(Color32::WHITE));
        assert_eq!(bytm.font, UiFontFamily::Inter);

        let clarity = PresetId::Clarity.spec();
        assert!(clarity.player_bar_floating);
        assert!(clarity.under_top);
        assert_eq!(clarity.page_bg, PageBg::Solid);
        assert!(!clarity.cover_on_pages(false));
        assert_eq!(clarity.solid_dark, Color32::from_rgb(0x0C, 0x0A, 0x0E));
        assert_eq!(clarity.resolved_solid_light(), Color32::from_rgb(0xF6, 0xF4, 0xF8));
        assert_eq!(clarity.bg_saturation, 1.5);
        assert_eq!(clarity.page_saturation, None);
        assert_eq!(clarity.page_cover_alpha, 1.0);
        assert_eq!(clarity.page_dim, 0.72);
        assert_eq!(clarity.np_dim, 0.25);
        assert_eq!(clarity.page_luma_floor, 0.0);
        assert!(!clarity.page_drift_glows);
        assert_eq!(clarity.play_button, PlayButtonStyle::Bare);
        assert_eq!(clarity.bar_height, 92.0);
        assert_eq!(clarity.bar_radius, 20);
        assert_eq!(clarity.bar_margin, [16.0, 5.0]);
        assert_eq!(clarity.bar_pad, Some([22.0, 8.0]));
        assert_eq!(clarity.bar_border_alpha, Some(0.08));
        assert_eq!(clarity.bar_light_alpha, Some(0.92));
        assert!(clarity.top_bar_glass.is_some());
        assert!(clarity.bar_glass.is_some());
        assert!(clarity.search_glass.is_some());
        assert!(clarity.search_drop_glass.is_some());
        assert_eq!(clarity.nav_item.hover_alpha, 0.12);
        assert_eq!(clarity.nav_item.selected_alpha, 0.10);
        assert!(clarity.controls.volume_on_hover);
        assert_eq!(clarity.progress_placement, ProgressPlacement::BottomEdge);
        assert_eq!(clarity.progress_px, 4.0);
        assert_eq!(clarity.progress_color, Some(Color32::WHITE));
        assert_eq!(clarity.progress_track_alpha, 0.14);
        assert_eq!(clarity.progress_alpha, 0.96);
        assert!(clarity.progress_thumb);
        assert_eq!(clarity.progress_thumb_px, 5.0);
        assert_eq!(clarity.transport_gap, Some(0.85));
        assert_eq!(clarity.time_at, TimeAt::UnderTransport);
        assert_eq!(clarity.time_alpha, Some(0.65));
        assert_eq!(clarity.thumb_px, Some(56.0));
        assert_eq!(clarity.thumb_radius, 4);
        assert_eq!(clarity.bar_title_px, 14.0);
        assert_eq!(clarity.bar_byline_px, 12.0);
        assert_eq!(clarity.bar_byline_alpha, Some(0.70));
        assert_eq!(clarity.cover_radius, 20);
        assert_eq!(clarity.panel_radius, 20);
        assert_eq!(clarity.menu_radius, 14);
        assert_eq!(clarity.menu_border_alpha, 0.08);
        assert_eq!(clarity.search_max_px, 700.0);
        assert_eq!(clarity.search_color, Some(Color32::from_rgb(0x0E, 0x0E, 0x12)));
        assert_eq!(clarity.search_drop_alpha, Some(0.55));
        assert!(clarity.row_look.accent_playing_title);
        assert_eq!(
            clarity.accent,
            AccentMode::Fixed(Color32::from_rgb(0x1D, 0xB9, 0x54))
        );
        assert_eq!(clarity.disc_secs, Some(10.0));
        assert_eq!(clarity.disc_slide_secs, 0.7);
        assert_eq!(clarity.font, UiFontFamily::Inter);

        let spicy = PresetId::Spicy.spec();
        assert!(spicy.bar_border);
        assert_eq!(spicy.top_bar_band, Some([0.35, 64.0]));
        assert!(spicy.top_bar_glass.is_some());
        assert!(spicy.bar_glass.is_some());
        assert_eq!(spicy.bg_saturation, 3.0);
        assert!(spicy.cover_controls);
        assert!(spicy.cover_progress);
        assert_eq!(spicy.cover_buttons, [46.0, 0.0, 1.1]);
        assert_eq!(spicy.cover_play_px, 90.0);
        assert!(spicy.cover_play_bare);
        assert_eq!(spicy.bar_alpha, 0.35);
        assert_eq!(spicy.sidebar_alpha, Some(0.35));
        assert_eq!(spicy.page_dim, 0.65);
        assert_eq!(spicy.np_dim, 0.65);
        assert_eq!(spicy.card_look.hover_scale, 1.03);
        assert_eq!(spicy.card_look.play_style, CardPlayStyle::BareCenter);
        assert_eq!(spicy.controls.hover_scale, 1.08);
        assert_eq!(spicy.controls.like_hover_scale, 1.28);
        assert_eq!(spicy.menu_look.item_slide, 4.0);
        assert_eq!(spicy.queue_look.radius, 12);
        assert_eq!(spicy.queue_look.thumb_radius, 7);
        assert_eq!(spicy.queue_look.surface_alpha, 0.0);
        assert_eq!(spicy.font, UiFontFamily::Inter);

        assert_eq!((spicy.heading_px, spicy.heading_weight), (26.0, FontWeight::ExtraBold));
        for id in [PresetId::AppleMusicRefine, PresetId::BetterYtm, PresetId::Clarity] {
            assert_eq!(id.spec().heading_px, 24.0, "{id:?}");
        }
        let fluent = PresetId::Fluent.spec();
        assert_eq!((fluent.heading_px, fluent.heading_weight), (20.0, FontWeight::SemiBold));
        assert_eq!(fluent.nav_style, NavStyle::LeftBar);
        assert!(fluent.top_bar_solid);
        assert_eq!(fluent.search_alpha, Some(0.06));
        assert_eq!(fluent.search_border_alpha, 0.07);
        assert_eq!(fluent.search_radius, 16);
        assert_eq!(fluent.bar_alpha, 0.0);
        assert!(fluent.top_bar_glass.is_none());
        assert!(fluent.bar_glass.is_none());
        assert_eq!(fluent.row_look.current_bar_px, 3.0);
        assert_eq!(fluent.solid_dark, Color32::from_rgb(0x20, 0x20, 0x20));
        assert_eq!(fluent.solid_light, Some(Color32::from_rgb(0xF3, 0xF3, 0xF3)));
        assert_eq!(fluent.resolved_solid_light(), Color32::from_rgb(0xF3, 0xF3, 0xF3));
        assert_eq!(fluent.font, UiFontFamily::SegoeUi);
        assert!(fluent.card_fill > 0.0);
        assert!(fluent.card_stroke > 0.0);
        assert!(fluent.card_look.hover_bg_alpha > 0.0);

        for frameless in [
            PresetId::AppleMusicRefine,
            PresetId::BetterYtm,
            PresetId::Spicy,
            PresetId::Clarity,
        ] {
            let s = frameless.spec();
            assert_eq!(s.card_fill, 0.0, "{frameless:?} card_fill");
            assert_eq!(s.card_stroke, 0.0, "{frameless:?} card_stroke");
            assert_eq!(s.card_look.hover_bg_alpha, 0.0, "{frameless:?} hover_bg_alpha");
        }
    }

    #[test]
    fn removed_preset_ids_deserialize_via_aliases() {
        let parse = |s: &str| -> PresetId {
            serde_json::from_str::<AppearanceConfig>(&format!(r#"{{"preset":"{s}"}}"#))
                .expect("legacy preset")
                .preset
        };
        for s in ["apple-music-v3", "appletify", "apple-music", "darky"] {
            assert_eq!(parse(s), PresetId::AppleMusicRefine, "{s}");
        }
        for s in [
            "wolfthee-theme-bytm",
            "ytm-rs",
            "classic",
            "lucid",
            "glassy-blur",
            "spinning-record",
            "minimal",
        ] {
            assert_eq!(parse(s), PresetId::BetterYtm, "{s}");
        }
        assert_eq!(parse("spicy-for-ytm"), PresetId::Spicy);
        for s in ["clarity-theme", "modern-player"] {
            assert_eq!(parse(s), PresetId::Clarity, "{s}");
        }
    }

    #[test]
    fn pass_2c_spicy_clarity_fluent_tokens_and_sidebar_border_and_row_image_dim() {
        let spicy = PresetId::Spicy.spec();
        assert_eq!((spicy.card_radius, spicy.thumb_radius), (10, 10));
        assert_eq!(spicy.card_look.image_dim, 0.50);
        assert_eq!(spicy.card_look.hover_scale, 1.03);
        assert_eq!((spicy.card_fill, spicy.card_stroke), (0.0, 0.0));
        assert_eq!(spicy.sidebar_alpha, Some(0.35));

        let clarity = PresetId::Clarity.spec();
        assert_eq!(clarity.page_bg, PageBg::Solid);
        assert!(!clarity.cover_on_pages(false));
        assert_eq!(clarity.solid_dark, Color32::from_rgb(0x0C, 0x0A, 0x0E));
        assert_eq!(clarity.resolved_solid_light(), Color32::from_rgb(0xF6, 0xF4, 0xF8));
        assert_eq!(clarity.sidebar_alpha, Some(0.55));
        assert_eq!(clarity.search_alpha, Some(0.55));
        assert_eq!(clarity.search_border_alpha, 0.08);
        assert_eq!((clarity.bar_height, clarity.bar_radius, clarity.bar_alpha), (92.0, 20, 0.86));
        assert_eq!((clarity.card_fill, clarity.card_stroke), (0.0, 0.0));

        let fluent = PresetId::Fluent.spec();
        assert_eq!((fluent.card_fill, fluent.card_stroke), (0.05, 0.07));
        assert_eq!(fluent.thumb_radius, 4);
        for id in PresetId::ALL {
            let s = id.spec();
            assert_eq!(s.row_look.image_dim, 0.5, "{id:?}");
            let want = if id == PresetId::BetterYtm { 0.10 } else { 0.0 };
            assert_eq!(s.sidebar_border, want, "{id:?}");
            if id != PresetId::Fluent {
                assert_eq!((s.card_fill, s.card_stroke), (0.0, 0.0), "{id:?}");
            }
        }
    }

    #[test]
    fn step_2d_fix1_bar_shadow_np_alpha_and_np_dim_tokens() {
        let c = |id: PresetId| id.spec();
        assert_eq!(c(PresetId::AppleMusicRefine).bar_shadow, Some([10.0, 40.0, 0.5]));
        assert_eq!(c(PresetId::Clarity).bar_shadow, Some([12.0, 40.0, 0.45]));
        assert_eq!(c(PresetId::Spicy).bar_shadow, Some([0.0, 24.0, 0.45]));
        let bytm = c(PresetId::BetterYtm);
        assert_eq!((bytm.bar_np_alpha, bytm.bar_np_no_edge), (Some(0.2), true));
        assert_eq!((bytm.np_dim, bytm.bg_saturation), (1.0, 1.1));
        assert_eq!(c(PresetId::Fluent).np_dim, 0.6);
    }
    #[test]
    fn queue_drawer_width_clamps_and_persists_with_default() {
        let legacy: AppearanceConfig = serde_json::from_str("{}").expect("legacy json");
        assert_eq!(legacy.queue_drawer_width, 340.0);
        assert_eq!(legacy.theme_family, ThemeFamily::Classic);

        let mut cfg = AppearanceConfig {
            queue_drawer_width: 900.0,
            ..Default::default()
        };
        cfg.sanitize();
        assert_eq!(cfg.queue_drawer_width, 520.0);
        cfg.queue_drawer_width = 120.0;
        cfg.sanitize();
        assert_eq!(cfg.queue_drawer_width, 260.0);

        let dir = std::env::temp_dir().join("bong_queue_width_test");
        let path = dir.join("config.json");
        cfg.queue_drawer_width = 412.0;
        cfg.save(&path);
        let reloaded = AppearanceConfig::load(&path);
        assert_eq!(reloaded.queue_drawer_width, 412.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bg_anim_and_disc_spin_power_guards_block_idle_and_hidden_states() {
        let active = BgAnimGuardInput {
            anim_bg: true,
            flat_bg: false,
            ambient_cover_sync: true,
            bg_speed: 1.0,
            is_playing: true,
            has_track: true,
            window_visible: true,
            window_minimized: false,
        };
        assert!(should_animate_bg(active));
        assert!(!should_animate_bg(BgAnimGuardInput { is_playing: false, ..active }));
        assert!(!should_animate_bg(BgAnimGuardInput { flat_bg: true, ..active }));
        assert!(!should_animate_bg(BgAnimGuardInput { window_visible: false, ..active }));
        assert!(!should_animate_bg(BgAnimGuardInput { window_minimized: true, ..active }));
        assert!(should_spin_disc(Some(10.0), true, true, true, false));
        assert!(!should_spin_disc(Some(10.0), false, true, true, false));
        assert!(!should_spin_disc(None, true, true, true, false));
    }

    #[test]
    fn appearance_config_deserializes_empty_and_partial_json_to_defaults() {
        let empty: AppearanceConfig = serde_json::from_str("{}").expect("empty");
        assert_eq!(empty.preset, PresetId::BetterYtm);
        let partial: AppearanceConfig =
            serde_json::from_str(r#"{"ui_zoom": 9.0, "bg_speed": -3.0}"#).expect("partial");
        let mut s = partial;
        s.sanitize();
        assert_eq!(s.ui_zoom, 1.5);
        assert_eq!(s.bg_speed, 0.0);
    }

    #[test]
    fn clarity_2c1_new_fields_leave_sibling_presets_on_stock_defaults() {
        for sib in [PresetId::AppleMusicRefine, PresetId::BetterYtm] {
            let s = sib.spec();
            assert_eq!(s.disc_secs, None, "{sib:?}");
            assert_eq!(s.disc_slide_secs, 0.0, "{sib:?}");
            assert_eq!(s.time_at, TimeAt::Right, "{sib:?}");
            assert_eq!(s.time_alpha, None, "{sib:?}");
            assert_eq!(s.transport_gap, None, "{sib:?}");
            assert_eq!(s.bar_pad, None, "{sib:?}");
            assert_eq!(s.bar_border_alpha, None, "{sib:?}");
            assert_eq!(s.bar_light_alpha, None, "{sib:?}");
            assert_eq!(s.thumb_px, None, "{sib:?}");
            assert_eq!(s.bar_title_px, 13.5, "{sib:?}");
            assert_eq!(s.bar_byline_px, 12.0, "{sib:?}");
            assert_eq!(s.bar_byline_alpha, None, "{sib:?}");
            assert_eq!(s.progress_track_alpha, 0.15, "{sib:?}");
            assert_eq!(s.progress_alpha, 1.0, "{sib:?}");
            assert_eq!(s.progress_thumb_px, 6.2, "{sib:?}");
            assert_eq!(s.panel_radius, 12, "{sib:?}");
            assert_eq!(s.menu_radius, 12, "{sib:?}");
            assert_eq!(s.menu_border_alpha, 0.0, "{sib:?}");
            assert_eq!(s.nav_item.selected_alpha, 0.09, "{sib:?}");
            assert_eq!(s.search_color, None, "{sib:?}");
            assert_eq!(s.search_drop_alpha, None, "{sib:?}");
            assert_eq!(s.text_dim_dark, None, "{sib:?}");
        }
        assert_eq!(
            PresetId::AppleMusicRefine.spec().page_luma_floor,
            crate::ui::classic::backdrop::STATIC_LUMA_FLOOR
        );
    }

    #[test]
    fn fluent_2c2_tokens_match_fluent_json_and_dwm_accent_parses() {
        let fluent = PresetId::Fluent.spec();
        assert_eq!(fluent.text_dim_dark, Some(Color32::from_rgb(0xC5, 0xC5, 0xC5)));
        assert_eq!(fluent.page_dim, 0.35);
        assert_eq!(fluent.progress_px, 4.0);
        assert_eq!(fluent.progress_thumb_px, 10.0);
        assert_eq!(
            fluent.progress_thumb_color,
            Some(Color32::from_rgb(0x45, 0x45, 0x45))
        );
        assert_eq!(fluent.progress_thumb_dot_frac, 0.6);
        assert_eq!(fluent.panel_radius, 8);
        assert_eq!(fluent.menu_radius, 8);
        assert_eq!(fluent.menu_border_alpha, 0.08);
        assert_eq!(fluent.sheet, Some([0.05, 8.0]));
        assert!(fluent.chip_accent);
        assert_eq!(fluent.nav_item.hover_alpha, 0.06);
        assert_eq!(fluent.nav_item.selected_alpha, 0.06);
        assert_eq!(PresetId::BetterYtm.spec().button_fill, [0.05, 0.05]);

        for other in [
            PresetId::AppleMusicRefine,
            PresetId::BetterYtm,
            PresetId::Spicy,
            PresetId::Clarity,
        ] {
            let s = other.spec();
            assert_eq!(s.sheet, None, "{other:?}");
            assert!(!s.chip_accent, "{other:?}");
            assert_eq!(s.progress_thumb_dot_frac, 0.0, "{other:?}");
            assert_eq!(s.progress_thumb_color, None, "{other:?}");
        }

        let win_blue = Color32::from_rgb(0x00, 0x78, 0xD7);
        assert_eq!(accent_from_dwm(Some(0xFFD7_7800), None), win_blue);
        assert_eq!(accent_from_dwm(None, Some(0xC400_78D7)), win_blue);
        assert_eq!(
            accent_from_dwm(Some(0xFF11_2233), Some(0xC400_78D7)),
            Color32::from_rgb(0x33, 0x22, 0x11)
        );
        assert_eq!(accent_from_dwm(None, None), FLUENT_FALLBACK_ACCENT);
    }

    #[test]
    fn spicy_2c3_tokens_match_spicy_json_and_leave_siblings_untouched() {
        let spicy = PresetId::Spicy.spec();
        assert_eq!(spicy.accent, AccentMode::Fixed(Color32::WHITE));
        assert_eq!(spicy.bg_saturation, 3.0);
        assert_eq!(spicy.page_dim, 0.65);
        assert_eq!(spicy.np_dim, 0.65);
        assert_eq!(spicy.crossfade_secs, 1.5);
        assert_eq!(spicy.bar_alpha, 0.35);
        assert!(spicy.bar_border);
        assert_eq!(spicy.bar_border_alpha, Some(0.08));
        assert_eq!(spicy.sidebar, SidebarStyle::Glass);
        assert_eq!(spicy.sidebar_alpha, Some(0.35));
        assert_eq!(spicy.top_bar_band, Some([0.35, 64.0]));
        assert_eq!(
            spicy.top_bar_glass,
            Some(GlassSpec {
                blur_px: 18.0,
                saturate: 1.6,
                contrast: 1.0,
            })
        );
        assert_eq!(spicy.progress_color, Some(Color32::WHITE));
        assert_eq!(spicy.progress_alpha, 0.85);
        assert_eq!(spicy.progress_track_alpha, 0.20);
        assert_eq!(spicy.bar_byline_alpha, Some(0.70));
        assert_eq!(spicy.artist_alpha, Some(0.70));
        assert_eq!(spicy.heading_px, 26.0);
        assert_eq!(spicy.heading_weight, FontWeight::ExtraBold);
        assert_eq!(spicy.heading_tracking_em, -0.02);
        assert_eq!(spicy.strap_alpha, 0.6);
        assert_eq!(spicy.card_radius, 10);
        assert_eq!(spicy.thumb_radius, 10);
        assert_eq!(spicy.cover_radius, 12);
        assert_eq!(spicy.card_look.hover_scale, 1.03);
        assert_eq!(spicy.card_look.hover_shadow, Some([6.0, 16.0, 0.30]));
        assert_eq!(spicy.card_look.image_dim, 0.50);
        assert_eq!(spicy.card_look.play_style, CardPlayStyle::BareCenter);
        assert_eq!(spicy.card_look.play_glyph_px, 24.0);
        assert!(spicy.card_look.shadow_rest);
        assert_eq!(spicy.card_look.subtitle_alpha, 0.75);
        assert!(spicy.cover_controls);
        assert!(spicy.cover_progress);
        assert_eq!(spicy.cover_buttons, [46.0, 0.0, 1.1]);
        assert_eq!(spicy.cover_play_px, 90.0);
        assert!(spicy.cover_play_bare);

        for sib in [
            PresetId::AppleMusicRefine,
            PresetId::BetterYtm,
            PresetId::Clarity,
            PresetId::Fluent,
        ] {
            let s = sib.spec();
            assert_eq!(s.heading_tracking_em, 0.0, "{sib:?}");
            assert_eq!(s.strap_alpha, 1.0, "{sib:?}");
            assert_eq!(s.card_look.play_glyph_px, 14.0, "{sib:?}");
            assert!(!s.card_look.shadow_rest, "{sib:?}");
            assert_eq!(s.card_look.subtitle_alpha, 1.0, "{sib:?}");
        }
    }
}
