//! Zero-dependency SVG path rasterizer (modeled on `ytm-rs/src/ui/vector.rs`)
//! supporting full SVG path commands (`M/L/H/V/C/S/Q/T/A/Z`), fill & stroke,
//! per-preset SVG icon sets, and a compact `<= 512x512` UNORM `IconAtlas`.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{
    Color32, ColorImage, Id, Painter, Pos2, Rect, TextureHandle, TextureId, TextureOptions, pos2,
};

use crate::ui::classic::preset::{PresetId, VectorIcon};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconKey {
    Gear,
    Equalizer,
    Keyboard,
    SpeakerMuted,
    SpeakerLow,
    SpeakerHigh,
    HeartOutline,
    HeartFilled,
    MoreVert,
    MoreHoriz,
    FullscreenEnter,
    FullscreenExit,
    Home,
    Explore,
    Feed,
    Library,
    Search,
    Artist,
    Play,
    Pause,
    PlayOutline,
    PauseOutline,
    Prev,
    Next,
    Shuffle,
    Randomize,
    BentoGrid,
    Tune,
    MinimizeWindow,
    MaximizeWindow,
    Repeat,
    RepeatOne,
    UpNext,
    Hamburger,
    Close,
    Layers,
    Palette,
    Clock,
    Trash,
    ChevronUp,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    BackArrow,
    Reload,
    MusicNote,
    UserSilhouette,
    Download,
    CheckCircle,
    Folder,
    MiniPlayer,
    RestoreWindow,
    NavVibeOutline,
    NavVibeFilled,
    NavHomeOutline,
    NavHomeFilled,
    NavExploreOutline,
    NavExploreFilled,
    NavLibraryOutline,
    NavLibraryFilled,
}

#[cfg(test)]
impl IconKey {
    pub const ALL_CORE: [IconKey; 41] = [
        Self::Home,
        Self::Explore,
        Self::Feed,
        Self::Library,
        Self::Gear,
        Self::Equalizer,
        Self::Keyboard,
        Self::Search,
        Self::Hamburger,
        Self::Reload,
        Self::Play,
        Self::Pause,
        Self::PlayOutline,
        Self::PauseOutline,
        Self::Prev,
        Self::Next,
        Self::Shuffle,
        Self::Randomize,
        Self::BentoGrid,
        Self::Tune,
        Self::MinimizeWindow,
        Self::MaximizeWindow,
        Self::Repeat,
        Self::RepeatOne,
        Self::UpNext,
        Self::SpeakerMuted,
        Self::SpeakerLow,
        Self::SpeakerHigh,
        Self::HeartOutline,
        Self::HeartFilled,
        Self::Trash,
        Self::Close,
        Self::Layers,
        Self::Palette,
        Self::Clock,
        Self::MoreVert,
        Self::MoreHoriz,
        Self::FullscreenEnter,
        Self::FullscreenExit,
        Self::ChevronDown,
        Self::ChevronUp,
    ];
}

const fn fill24(d: &'static str) -> VectorIcon {
    VectorIcon {
        view: [24.0, 24.0],
        origin: [0.0, 0.0],
        d,
        flip: false,
        stroke: 0.0,
    }
}

const fn stroke24(d: &'static str, stroke: f32) -> VectorIcon {
    VectorIcon {
        view: [24.0, 24.0],
        origin: [0.0, 0.0],
        d,
        flip: false,
        stroke,
    }
}

const ICON_GEAR: [VectorIcon; 1] = [fill24(
    "M 19.14 12.94 C 19.18 12.64 19.2 12.33 19.2 12 C 19.2 11.68 19.18 11.36 19.13 11.06 L 21.16 9.48 C 21.34 9.34 21.39 9.07 21.28 8.86 L 19.36 5.54 C 19.24 5.33 18.99 5.26 18.77 5.33 L 16.38 6.29 C 15.88 5.91 15.35 5.59 14.76 5.35 L 14.4 2.81 C 14.36 2.57 14.16 2.4 13.92 2.4 L 10.08 2.4 C 9.84 2.4 9.65 2.57 9.61 2.81 L 9.25 5.35 C 8.66 5.59 8.12 5.92 7.63 6.29 L 5.24 5.33 C 5.02 5.25 4.77 5.33 4.65 5.54 L 2.74 8.86 C 2.62 9.08 2.66 9.34 2.86 9.48 L 4.89 11.06 C 4.84 11.36 4.8 11.69 4.8 12 C 4.8 12.31 4.82 12.64 4.87 12.94 L 2.84 14.52 C 2.66 14.66 2.61 14.93 2.72 15.14 L 4.64 18.46 C 4.76 18.67 5.01 18.74 5.23 18.67 L 7.62 17.71 C 8.12 18.09 8.65 18.41 9.24 18.65 L 9.6 21.19 C 9.65 21.43 9.84 21.6 10.08 21.6 L 13.92 21.6 C 14.16 21.6 14.36 21.43 14.39 21.19 L 14.75 18.65 C 15.34 18.41 15.88 18.09 16.37 17.71 L 18.76 18.67 C 18.98 18.75 19.23 18.67 19.35 18.46 L 21.27 15.14 C 21.39 14.92 21.34 14.66 21.15 14.52 Z M 12 15.6 A 3.6 3.6 0 1 1 12 8.4 A 3.6 3.6 0 1 1 12 15.6 Z",
)];

const ICON_SPEAKER_MUTED: [VectorIcon; 2] = [
    fill24("M 3 9.5 L 7.2 9.5 L 12 5 L 12 19 L 7.2 14.5 L 3 14.5 Z"),
    stroke24("M 15.5 9 L 20.5 15 M 20.5 9 L 15.5 15", 1.9),
];

const ICON_SPEAKER_LOW: [VectorIcon; 2] = [
    fill24("M 3 9.5 L 7.2 9.5 L 12 5 L 12 19 L 7.2 14.5 L 3 14.5 Z"),
    stroke24("M 15.5 8.5 Q 18.2 12 15.5 15.5", 1.85),
];

const ICON_SPEAKER_HIGH: [VectorIcon; 2] = [
    fill24("M 3 9.5 L 7.2 9.5 L 12 5 L 12 19 L 7.2 14.5 L 3 14.5 Z"),
    stroke24("M 15 8.8 Q 17.4 12 15 15.2 M 18 6 Q 22 12 18 18", 1.85),
];

const ICON_HEART_OUTLINE: [VectorIcon; 1] = [stroke24(
    "M 10.6 19.8 C 7.5 17.5 3.8 13.5 3.8 8.9 C 3.8 6.0 5.8 4.0 8.5 4.0 C 10.0 4.0 11.0 4.7 11.5 5.5 C 11.7 5.8 12.3 5.8 12.5 5.5 C 13.0 4.7 14.0 4.0 15.5 4.0 C 18.2 4.0 20.2 6.0 20.2 8.9 C 20.2 13.5 16.5 17.5 13.4 19.8 C 12.4 20.5 11.6 20.5 10.6 19.8 Z",
    2.35,
)];

const ICON_HEART_FILLED: [VectorIcon; 1] = [fill24(
    "M 12 21.1 C 12 21.1 3.2 15.1 3.2 8.7 C 3.2 5.4 5.8 3.2 8.6 3.2 C 10.3 3.2 11.5 4.2 12 5.4 C 12.5 4.2 13.7 3.2 15.4 3.2 C 18.2 3.2 20.8 5.4 20.8 8.7 C 20.8 15.1 12 21.1 12 21.1 Z",
)];

const ICON_MORE_VERT: [VectorIcon; 3] = [
    fill24("M 12 5 A 1.75 1.75 0 1 1 12 8.5 A 1.75 1.75 0 1 1 12 5 Z"),
    fill24("M 12 10.25 A 1.75 1.75 0 1 1 12 13.75 A 1.75 1.75 0 1 1 12 10.25 Z"),
    fill24("M 12 15.5 A 1.75 1.75 0 1 1 12 19 A 1.75 1.75 0 1 1 12 15.5 Z"),
];

const ICON_MORE_HORIZ: [VectorIcon; 3] = [
    fill24("M 6 10.25 A 1.75 1.75 0 1 1 6 13.75 A 1.75 1.75 0 1 1 6 10.25 Z"),
    fill24("M 12 10.25 A 1.75 1.75 0 1 1 12 13.75 A 1.75 1.75 0 1 1 12 10.25 Z"),
    fill24("M 18 10.25 A 1.75 1.75 0 1 1 18 13.75 A 1.75 1.75 0 1 1 18 10.25 Z"),
];

const ICON_FULLSCREEN_ENTER: [VectorIcon; 1] = [stroke24(
    "M 4 9 L 4 4 L 9 4 M 15 4 L 20 4 L 20 9 M 20 15 L 20 20 L 15 20 M 9 20 L 4 20 L 4 15",
    1.9,
)];

const ICON_FULLSCREEN_EXIT: [VectorIcon; 1] = [stroke24(
    "M 9 4 L 9 9 L 4 9 M 15 4 L 15 9 L 20 9 M 15 20 L 15 15 L 20 15 M 9 20 L 9 15 L 4 15",
    1.9,
)];

const ICON_HOME: [VectorIcon; 1] = [stroke24(
    "M 3 10.5 L 12 3.5 L 21 10.5 M 5.5 9.5 L 5.5 20 L 10 20 L 10 14 L 14 14 L 14 20 L 18.5 20 L 18.5 9.5",
    2.0,
)];

const ICON_EXPLORE: [VectorIcon; 2] = [
    stroke24("M 12 3 A 9 9 0 1 1 12 21 A 9 9 0 1 1 12 3 Z", 2.0),
    fill24("M 16.0 8.0 L 13.5 13.5 L 8.0 16.0 L 10.5 10.5 Z"),
];

const ICON_FEED: [VectorIcon; 3] = [
    stroke24("M 5 19 A 1 1 0 1 1 5 17 A 1 1 0 1 1 5 19 Z", 1.8),
    stroke24("M 4.5 11 A 8.5 8.5 0 0 1 13 19.5", 2.0),
    stroke24("M 4.5 5.5 A 14 14 0 0 1 18.5 19.5", 2.0),
];

// Lucide `library` (matches ytm-rs icon::LIBRARY: three upright books + leaning book).
const ICON_LIBRARY: [VectorIcon; 1] = [stroke24(
    "M 16 6 L 20 20 M 12 6 V 20 M 8 8 V 20 M 4 4 V 20",
    2.0,
)];

const ICON_SEARCH: [VectorIcon; 2] = [
    stroke24("M 10.5 4 A 6.5 6.5 0 1 1 10.5 17 A 6.5 6.5 0 1 1 10.5 4 Z", 1.95),
    stroke24("M 15.4 15.4 L 20.5 20.5", 2.1),
];

const ICON_ARTIST: [VectorIcon; 2] = [
    stroke24("M 12 4.2 A 3.8 3.8 0 1 1 12 11.8 A 3.8 3.8 0 1 1 12 4.2 Z", 1.9),
    stroke24("M 5 19.8 C 5 15.8 8.1 14 12 14 C 15.9 14 19 15.8 19 19.8", 1.9),
];

const ICON_PLAY: [VectorIcon; 1] = [fill24("M 6.8 4.4 L 19.6 12 L 6.8 19.6 Z")];

const ICON_PAUSE: [VectorIcon; 1] = [fill24(
    "M 6.2 4.6 H 9.6 Q 10.2 4.6 10.2 5.2 V 18.8 Q 10.2 19.4 9.6 19.4 H 6.2 Q 5.6 19.4 5.6 18.8 V 5.2 Q 5.6 4.6 6.2 4.6 Z M 14.4 4.6 H 17.8 Q 18.4 4.6 18.4 5.2 V 18.8 Q 18.4 19.4 17.8 19.4 H 14.4 Q 13.8 19.4 13.8 18.8 V 5.2 Q 13.8 4.6 14.4 4.6 Z",
)];

const ICON_PLAY_OUTLINE: [VectorIcon; 1] =
    [stroke24("M 6 3.5 L 19.5 12 L 6 20.5 Z", 2.0)];

const ICON_PAUSE_OUTLINE: [VectorIcon; 1] = [stroke24(
    "M 6 4 H 10 V 20 H 6 Z M 14 4 H 18 V 20 H 14 Z",
    1.9,
)];

const ICON_PREV: [VectorIcon; 1] =
    [fill24("M 4.5 5 L 7.2 5 L 7.2 19 L 4.5 19 Z M 19.5 5 L 9.0 12 L 19.5 19 Z")];

const ICON_NEXT: [VectorIcon; 1] =
    [fill24("M 4.5 5 L 15.0 12 L 4.5 19 Z M 16.8 5 L 19.5 5 L 19.5 19 L 16.8 19 Z")];

const ICON_SHUFFLE: [VectorIcon; 2] = [
    stroke24(
        "M 3 7 L 7.8 7 L 15.2 17 L 20.5 17 M 3 17 L 7.8 17 L 15.2 7 L 20.5 7",
        1.85,
    ),
    fill24("M 17.5 4.4 L 21.2 7 L 17.5 9.6 Z M 17.5 14.4 L 21.2 17 L 17.5 19.6 Z"),
];

const ICON_REPEAT: [VectorIcon; 2] = [
    stroke24(
        "M 17.2 6.8 L 6.8 6.8 C 5.1 6.8 4 7.9 4 9.6 L 4 12 M 6.8 17.2 L 17.2 17.2 C 18.9 17.2 20 16.1 20 14.4 L 20 12",
        1.85,
    ),
    fill24("M 15.6 4.1 L 19.4 6.8 L 15.6 9.5 Z M 8.4 14.5 L 4.6 17.2 L 8.4 19.9 Z"),
];

const ICON_REPEAT_ONE: [VectorIcon; 3] = [
    stroke24(
        "M 17.2 6.8 L 6.8 6.8 C 5.1 6.8 4 7.9 4 9.6 L 4 12 M 6.8 17.2 L 17.2 17.2 C 18.9 17.2 20 16.1 20 14.4 L 20 12",
        1.85,
    ),
    fill24("M 15.6 4.1 L 19.4 6.8 L 15.6 9.5 Z M 8.4 14.5 L 4.6 17.2 L 8.4 19.9 Z"),
    stroke24("M 10.7 10.1 L 12.4 9.2 L 12.4 15.2", 1.85),
];

const ICON_UP_NEXT: [VectorIcon; 2] = [
    stroke24(
        "M 3.5 6.5 L 20.5 6.5 M 3.5 12 L 20.5 12 M 3.5 17.5 L 12.5 17.5",
        1.9,
    ),
    fill24("M 15.5 14.6 L 20.5 17.6 L 15.5 20.6 Z"),
];

const ICON_HAMBURGER: [VectorIcon; 1] =
    [stroke24("M 4 6.5 L 20 6.5 M 4 12 L 20 12 M 4 17.5 L 20 17.5", 2.0)];

const ICON_CLOSE: [VectorIcon; 1] =
    [stroke24("M 6.2 6.2 L 17.8 17.8 M 17.8 6.2 L 6.2 17.8", 2.35)];

const ICON_LAYERS: [VectorIcon; 2] = [
    stroke24(
        "M 10.7 4.4 Q 12 3.5 13.3 4.4 L 19.1 8.4 Q 20.6 9.5 19.1 10.6 L 13.3 14.6 Q 12 15.5 10.7 14.6 L 4.9 10.6 Q 3.4 9.5 4.9 8.4 Z",
        2.35,
    ),
    stroke24("M 4.2 14.4 L 10.7 19.0 Q 12 19.9 13.3 19.0 L 19.8 14.4", 2.35),
];

const ICON_PALETTE: [VectorIcon; 5] = [
    stroke24(
        "M 12 3.2 C 7.0 3.2 3.2 7.0 3.2 12.0 C 3.2 16.9 7.1 20.8 12.0 20.8 C 13.5 20.8 14.5 19.8 14.5 18.6 C 14.5 18.0 14.2 17.5 13.9 17.1 C 13.5 16.7 13.3 16.2 13.3 15.7 C 13.3 14.6 14.2 13.8 15.3 13.8 H 17.2 C 19.3 13.8 20.8 12.2 20.8 10.1 C 20.8 6.1 16.9 3.2 12.0 3.2 Z",
        2.1,
    ),
    fill24("M 7.6 10.15 A 1.25 1.25 0 1 1 7.6 12.65 A 1.25 1.25 0 1 1 7.6 10.15 Z"),
    fill24("M 9.8 6.35 A 1.25 1.25 0 1 1 9.8 8.85 A 1.25 1.25 0 1 1 9.8 6.35 Z"),
    fill24("M 14.2 6.35 A 1.25 1.25 0 1 1 14.2 8.85 A 1.25 1.25 0 1 1 14.2 6.35 Z"),
    fill24("M 16.8 9.15 A 1.25 1.25 0 1 1 16.8 11.65 A 1.25 1.25 0 1 1 16.8 9.15 Z"),
];

const ICON_CLOCK: [VectorIcon; 2] = [
    stroke24("M 12 3.4 A 8.6 8.6 0 1 1 12 20.6 A 8.6 8.6 0 1 1 12 3.4 Z", 2.15),
    stroke24("M 12 7.4 V 12.2 L 15.4 14.6", 2.15),
];

const ICON_TRASH: [VectorIcon; 1] = [stroke24(
    "M 3 6 L 21 6 M 19 6 L 19 20 C 19 21 18 22 17 22 L 7 22 C 6 22 5 21 5 20 L 5 6 M 8 6 L 8 4 C 8 3 9 2 10 2 L 14 2 C 15 2 16 3 16 4 L 16 6 M 10 11 L 10 17 M 14 11 L 14 17",
    1.9,
)];

const ICON_CHEVRON_UP: [VectorIcon; 1] = [stroke24("M 5 15.5 L 12 8.5 L 19 15.5", 2.1)];
const ICON_CHEVRON_DOWN: [VectorIcon; 1] = [stroke24("M 5 8.5 L 12 15.5 L 19 8.5", 2.1)];
const ICON_CHEVRON_LEFT: [VectorIcon; 1] = [stroke24("M 15.5 5 L 8.5 12 L 15.5 19", 2.1)];
const ICON_CHEVRON_RIGHT: [VectorIcon; 1] = [stroke24("M 8.5 5 L 15.5 12 L 8.5 19", 2.1)];

const ICON_BACK_ARROW: [VectorIcon; 1] =
    [stroke24("M 19.5 12 L 5 12 M 11 6 L 5 12 L 11 18", 2.0)];

const ICON_RELOAD: [VectorIcon; 2] = [
    stroke24(
        "M 21 12 A 9 9 0 1 1 12 3 C 14.52 3 16.93 4 18.74 5.74 L 21 8",
        1.9,
    ),
    stroke24("M 21 3 L 21 8 L 16 8", 1.9),
];

const ICON_MUSIC_NOTE: [VectorIcon; 2] = [
    fill24("M 8.5 14.5 A 3 3 0 1 1 8.5 20.5 A 3 3 0 1 1 8.5 14.5 Z"),
    stroke24("M 10.6 17.2 L 10.6 5.2 L 18.5 8.5", 2.2),
];

const ICON_USER_SILHOUETTE: [VectorIcon; 2] = [
    fill24("M 12 4.6 A 3.6 3.6 0 1 1 12 11.8 A 3.6 3.6 0 1 1 12 4.6 Z"),
    fill24("M 5.2 19.6 C 5.6 15.2 8.4 13.4 12 13.4 C 15.6 13.4 18.4 15.2 18.8 19.6 Z"),
];

const ICON_DOWNLOAD: [VectorIcon; 2] = [
    stroke24("M 12 4 L 12 15 M 7.5 10.5 L 12 15 L 16.5 10.5", 2.0),
    stroke24("M 4.5 16.5 L 4.5 19.2 Q 4.5 20 5.3 20 L 18.7 20 Q 19.5 20 19.5 19.2 L 19.5 16.5", 2.0),
];

const ICON_CHECK_CIRCLE: [VectorIcon; 2] = [
    stroke24("M 12 3 A 9 9 0 1 1 12 21 A 9 9 0 1 1 12 3 Z", 1.9),
    stroke24("M 8.2 12.2 L 10.9 14.9 L 15.9 9.5", 2.0),
];

const ICON_FOLDER: [VectorIcon; 1] = [stroke24(
    "M 3.5 6.5 Q 3.5 5 5 5 L 9.5 5 L 11.5 7.5 L 19 7.5 Q 20.5 7.5 20.5 9 L 20.5 18 Q 20.5 19.5 19 19.5 L 5 19.5 Q 3.5 19.5 3.5 18 Z",
    1.9,
)];

const ICON_MINI_PLAYER: [VectorIcon; 2] = [
    stroke24(
        "M 3.5 5.5 Q 3.5 4 5 4 L 19 4 Q 20.5 4 20.5 5.5 L 20.5 18.5 Q 20.5 20 19 20 L 5 20 Q 3.5 20 3.5 18.5 Z",
        1.85,
    ),
    fill24("M 11.5 12.2 Q 11.5 11.2 12.5 11.2 L 17.5 11.2 Q 18.5 11.2 18.5 12.2 L 18.5 16.5 Q 18.5 17.5 17.5 17.5 L 12.5 17.5 Q 11.5 17.5 11.5 16.5 Z"),
];

const ICON_RESTORE_WINDOW: [VectorIcon; 2] = [
    stroke24("M 10 6 L 16 6 Q 18 6 18 8 L 18 14", 2.35),
    stroke24("M 17.2 6.8 L 6.5 17.5", 2.35),
];

// Material 3 Expressive Nav Tab Icons: bold rounded outlines (inactive) and solid silhouettes (active).
const ICON_NAV_VIBE_OUTLINE: [VectorIcon; 3] = [
    stroke24("M 10 16.5 L 10 6.2 Q 10 5.1 11.1 4.9 L 18 3.6 Q 19 3.4 19 4.5 L 19 14.5", 2.05),
    stroke24("M 7.5 19.8 A 2.8 2.8 0 1 1 7.5 14.2 A 2.8 2.8 0 1 1 7.5 19.8 Z", 2.0),
    stroke24("M 16.2 17.8 A 2.8 2.8 0 1 1 16.2 12.2 A 2.8 2.8 0 1 1 16.2 17.8 Z", 2.0),
];

const ICON_NAV_VIBE_FILLED: [VectorIcon; 3] = [
    fill24("M 9.4 5.2 Q 9.4 4.1 10.5 3.9 L 18.8 2.4 Q 20 2.2 20 3.4 L 20 14.6 H 17.6 V 7.2 L 11.8 8.3 V 17 H 9.4 Z"),
    fill24("M 7.4 20.6 A 3.4 3.4 0 1 1 7.4 13.8 A 3.4 3.4 0 1 1 7.4 20.6 Z"),
    fill24("M 16.6 18.6 A 3.4 3.4 0 1 1 16.6 11.8 A 3.4 3.4 0 1 1 16.6 18.6 Z"),
];

const ICON_NAV_HOME_OUTLINE: [VectorIcon; 1] = [stroke24(
    "M 4 10.2 L 12 3.8 L 20 10.2 V 18.6 Q 20 20 18.6 20 H 14.5 V 14.2 Q 14.5 13 13.3 13 H 10.7 Q 9.5 13 9.5 14.2 V 20 H 5.4 Q 4 20 4 18.6 Z",
    2.05,
)];

const ICON_NAV_HOME_FILLED: [VectorIcon; 1] = [fill24(
    "M 3.2 10.2 L 11.2 3.4 Q 12 2.7 12.8 3.4 L 20.8 10.2 Q 21.3 10.7 20.6 11.1 H 19.6 V 18.8 Q 19.6 20.4 18 20.4 H 14.3 V 14.5 Q 14.3 13.3 13.1 13.3 H 10.9 Q 9.7 13.3 9.7 14.5 V 20.4 H 6 Q 4.4 20.4 4.4 18.8 V 11.1 H 3.4 Q 2.7 10.7 3.2 10.2 Z",
)];

const ICON_NAV_EXPLORE_OUTLINE: [VectorIcon; 2] = [
    stroke24("M 12 3.4 A 8.6 8.6 0 1 1 12 20.6 A 8.6 8.6 0 1 1 12 3.4 Z", 2.05),
    fill24("M 16.4 7.6 L 13.7 13.7 L 7.6 16.4 L 10.3 10.3 Z"),
];

const ICON_NAV_EXPLORE_FILLED: [VectorIcon; 1] = [fill24(
    "M 12 2.6 A 9.4 9.4 0 1 1 12 21.4 A 9.4 9.4 0 1 1 12 2.6 Z M 16.6 7.4 L 10.1 10.1 L 7.4 16.6 L 13.9 13.9 Z",
)];

const ICON_NAV_LIBRARY_OUTLINE: [VectorIcon; 2] = [
    stroke24("M 4.4 6 Q 4.4 4.6 5.8 4.6 H 8.6 Q 10 4.6 10 6 V 18.2 Q 10 19.6 8.6 19.6 H 5.8 Q 4.4 19.6 4.4 18.2 Z", 2.0),
    stroke24("M 13.4 5.5 L 15.8 4.8 Q 17 4.4 17.4 5.6 L 20.4 17.4 Q 20.8 18.6 19.6 19 L 17.2 19.7 Q 16 20.1 15.6 18.9 L 12.6 7.1 Q 12.2 5.9 13.4 5.5 Z", 2.0),
];

const ICON_NAV_LIBRARY_FILLED: [VectorIcon; 2] = [
    fill24("M 3.6 5.4 Q 3.6 3.8 5.2 3.8 H 9 Q 10.6 3.8 10.6 5.4 V 18.8 Q 10.6 20.4 9 20.4 H 5.2 Q 3.6 20.4 3.6 18.8 Z"),
    fill24("M 13.1 4.6 L 16.2 3.8 Q 17.7 3.4 18.1 4.9 L 21.2 17.8 Q 21.6 19.3 20.1 19.7 L 17 20.5 Q 15.5 20.9 15.1 19.4 L 12 6.5 Q 11.6 5 13.1 4.6 Z"),
];

const ICON_RANDOMIZE: [VectorIcon; 4] = [
    stroke24("M 12 4 H 5.5 Q 3 4 3 6.5 V 18.5 Q 3 21 5.5 21 H 17.5 Q 20 21 20 18.5 V 12", 2.0),
    fill24("M 8 7.5 A 1.5 1.5 0 1 1 8 10.5 A 1.5 1.5 0 1 1 8 7.5 Z"),
    fill24("M 15 14.5 A 1.5 1.5 0 1 1 15 17.5 A 1.5 1.5 0 1 1 15 14.5 Z"),
    fill24("M 17.5 2 Q 18 1 18.5 2 L 19.5 4.5 L 22 5.5 Q 23 6 22 6.5 L 19.5 7.5 L 18.5 10 Q 18 11 17.5 10 L 16.5 7.5 L 14 6.5 Q 13 6 14 5.5 L 16.5 4.5 Z"),
];
const ICON_BENTO_GRID: [VectorIcon; 4] = [
    fill24("M 5 3 H 9 Q 11 3 11 5 V 9 Q 11 11 9 11 H 5 Q 3 11 3 9 V 5 Q 3 3 5 3 Z"),
    fill24("M 15 3 H 19 Q 21 3 21 5 V 9 Q 21 11 19 11 H 15 Q 13 11 13 9 V 5 Q 13 3 15 3 Z"),
    fill24("M 5 13 H 9 Q 11 13 11 15 V 19 Q 11 21 9 21 H 5 Q 3 21 3 19 V 15 Q 3 13 5 13 Z"),
    fill24("M 15 13 H 19 Q 21 13 21 15 V 19 Q 21 21 19 21 H 15 Q 13 21 13 19 V 15 Q 13 13 15 13 Z"),
];
const ICON_TUNE: [VectorIcon; 3] = [
    stroke24("M 4 6 H 10 M 10 3.5 V 8.5 M 10 6 H 20", 2.0),
    stroke24("M 4 12 H 15 M 15 9.5 V 14.5 M 15 12 H 20", 2.0),
    stroke24("M 4 18 H 12 M 12 15.5 V 20.5 M 12 18 H 20", 2.0),
];
const ICON_MINIMIZE_WINDOW: [VectorIcon; 1] = [stroke24("M 5 12 H 19", 2.0)];
const ICON_MAXIMIZE_WINDOW: [VectorIcon; 1] = [
    stroke24("M 6 4.5 H 18 Q 19.5 4.5 19.5 6 V 18 Q 19.5 19.5 18 19.5 H 6 Q 4.5 19.5 4.5 18 V 6 Q 4.5 4.5 6 4.5 Z", 1.8),
];

const ICON_EQUALIZER: [VectorIcon; 1] = [
    stroke24("M 5 20 V 10 M 12 20 V 4 M 19 20 V 13", 2.6),
];
const ICON_KEYBOARD: [VectorIcon; 2] = [
    stroke24("M 4 5 H 20 Q 22 5 22 7 V 17 Q 22 19 20 19 H 4 Q 2 19 2 17 V 7 Q 2 5 4 5 Z", 1.8),
    stroke24("M 6 9 H 6.1 M 10 9 H 10.1 M 14 9 H 14.1 M 18 9 H 18.1 M 6 13 H 6.1 M 10 13 H 14 M 18 13 H 18.1", 1.9),
];

fn fallback_layers(key: IconKey) -> &'static [VectorIcon] {
    match key {
        IconKey::Gear => &ICON_GEAR,
        IconKey::Equalizer => &ICON_EQUALIZER,
        IconKey::Keyboard => &ICON_KEYBOARD,
        IconKey::SpeakerMuted => &ICON_SPEAKER_MUTED,
        IconKey::SpeakerLow => &ICON_SPEAKER_LOW,
        IconKey::SpeakerHigh => &ICON_SPEAKER_HIGH,
        IconKey::HeartOutline => &ICON_HEART_OUTLINE,
        IconKey::HeartFilled => &ICON_HEART_FILLED,
        IconKey::MoreVert => &ICON_MORE_VERT,
        IconKey::MoreHoriz => &ICON_MORE_HORIZ,
        IconKey::FullscreenEnter => &ICON_FULLSCREEN_ENTER,
        IconKey::FullscreenExit => &ICON_FULLSCREEN_EXIT,
        IconKey::Home => &ICON_HOME,
        IconKey::Explore => &ICON_EXPLORE,
        IconKey::Feed => &ICON_FEED,
        IconKey::Library => &ICON_LIBRARY,
        IconKey::Search => &ICON_SEARCH,
        IconKey::Artist => &ICON_ARTIST,
        IconKey::Play => &ICON_PLAY,
        IconKey::Pause => &ICON_PAUSE,
        IconKey::PlayOutline => &ICON_PLAY_OUTLINE,
        IconKey::PauseOutline => &ICON_PAUSE_OUTLINE,
        IconKey::Prev => &ICON_PREV,
        IconKey::Next => &ICON_NEXT,
        IconKey::Shuffle => &ICON_SHUFFLE,
        IconKey::Randomize => &ICON_RANDOMIZE,
        IconKey::BentoGrid => &ICON_BENTO_GRID,
        IconKey::Tune => &ICON_TUNE,
        IconKey::MinimizeWindow => &ICON_MINIMIZE_WINDOW,
        IconKey::MaximizeWindow => &ICON_MAXIMIZE_WINDOW,
        IconKey::Repeat => &ICON_REPEAT,
        IconKey::RepeatOne => &ICON_REPEAT_ONE,
        IconKey::UpNext => &ICON_UP_NEXT,
        IconKey::Hamburger => &ICON_HAMBURGER,
        IconKey::Close => &ICON_CLOSE,
        IconKey::Layers => &ICON_LAYERS,
        IconKey::Palette => &ICON_PALETTE,
        IconKey::Clock => &ICON_CLOCK,
        IconKey::Trash => &ICON_TRASH,
        IconKey::ChevronUp => &ICON_CHEVRON_UP,
        IconKey::ChevronDown => &ICON_CHEVRON_DOWN,
        IconKey::ChevronLeft => &ICON_CHEVRON_LEFT,
        IconKey::ChevronRight => &ICON_CHEVRON_RIGHT,
        IconKey::BackArrow => &ICON_BACK_ARROW,
        IconKey::Reload => &ICON_RELOAD,
        IconKey::MusicNote => &ICON_MUSIC_NOTE,
        IconKey::UserSilhouette => &ICON_USER_SILHOUETTE,
        IconKey::Download => &ICON_DOWNLOAD,
        IconKey::CheckCircle => &ICON_CHECK_CIRCLE,
        IconKey::Folder => &ICON_FOLDER,
        IconKey::MiniPlayer => &ICON_MINI_PLAYER,
        IconKey::RestoreWindow => &ICON_RESTORE_WINDOW,
        IconKey::NavVibeOutline => &ICON_NAV_VIBE_OUTLINE,
        IconKey::NavVibeFilled => &ICON_NAV_VIBE_FILLED,
        IconKey::NavHomeOutline => &ICON_NAV_HOME_OUTLINE,
        IconKey::NavHomeFilled => &ICON_NAV_HOME_FILLED,
        IconKey::NavExploreOutline => &ICON_NAV_EXPLORE_OUTLINE,
        IconKey::NavExploreFilled => &ICON_NAV_EXPLORE_FILLED,
        IconKey::NavLibraryOutline => &ICON_NAV_LIBRARY_OUTLINE,
        IconKey::NavLibraryFilled => &ICON_NAV_LIBRARY_FILLED,
    }
}

pub enum ResolvedIcon {
    Single(VectorIcon),
    Layers(&'static [VectorIcon]),
}

impl ResolvedIcon {
    pub fn as_slice(&self) -> &[VectorIcon] {
        match self {
            Self::Single(icon) => std::slice::from_ref(icon),
            Self::Layers(layers) => layers,
        }
    }
}

fn preset_override(preset: PresetId, key: IconKey) -> Option<VectorIcon> {
    let icons = preset.spec().icons;
    match key {
        IconKey::Home => icons.home,
        IconKey::Explore => icons.explore,
        IconKey::Library => icons.library,
        IconKey::Prev => icons.previous,
        IconKey::Next => icons.next,
        IconKey::UpNext => icons.up_next,
        IconKey::MusicNote => icons.music_note,
        _ => None,
    }
}

pub fn resolve_icon(preset: PresetId, key: IconKey) -> (bool, ResolvedIcon) {
    if let Some(ov) = preset_override(preset, key) {
        (true, ResolvedIcon::Single(ov))
    } else {
        (false, ResolvedIcon::Layers(fallback_layers(key)))
    }
}

struct Tokens<'a> {
    s: &'a [u8],
    i: usize,
}

impl Tokens<'_> {
    fn skip(&mut self) {
        while self.i < self.s.len()
            && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',')
        {
            self.i += 1;
        }
    }

    fn command_or_number(&mut self) -> Option<Option<u8>> {
        self.skip();
        let c = *self.s.get(self.i)?;
        if c.is_ascii_alphabetic() {
            self.i += 1;
            Some(Some(c))
        } else {
            Some(None)
        }
    }

    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let c = *self.s.get(self.i)?;
        self.i += 1;
        Some(c == b'1')
    }

    fn number(&mut self) -> Option<f32> {
        self.skip();
        let begin = self.i;
        let (mut dot, mut digits) = (false, false);
        while let Some(&c) = self.s.get(self.i) {
            let at_start = self.i == begin;
            match c {
                b'+' | b'-' if at_start => {}
                b'+' | b'-' if matches!(self.s[self.i - 1], b'e' | b'E') => {}
                b'0'..=b'9' => digits = true,
                b'.' if !dot => dot = true,
                b'e' | b'E' if digits => {}
                _ => break,
            }
            self.i += 1;
        }
        std::str::from_utf8(&self.s[begin..self.i]).ok()?.parse().ok()
    }
}

#[allow(clippy::too_many_arguments)]
fn arc(
    out: &mut Vec<[f32; 2]>,
    from: [f32; 2],
    to: [f32; 2],
    rx: f32,
    ry: f32,
    rot: f32,
    large: bool,
    sweep: bool,
) {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 || from == to {
        out.push(to);
        return;
    }
    let (sin, cos) = rot.to_radians().sin_cos();
    let (dx, dy) = ((from[0] - to[0]) * 0.5, (from[1] - to[1]) * 0.5);
    let (x1, y1) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let k = x1 * x1 / (rx * rx) + y1 * y1 / (ry * ry);
    if k > 1.0 {
        let s = k.sqrt();
        rx *= s;
        ry *= s;
    }
    let num = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let den = (rx * rx * y1 * y1 + ry * ry * x1 * x1).max(1e-6);
    let co = (num / den).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let (cxp, cyp) = (co * rx * y1 / ry, -co * ry * x1 / rx);
    let (cx, cy) = (
        cos * cxp - sin * cyp + (from[0] + to[0]) * 0.5,
        sin * cxp + cos * cyp + (from[1] + to[1]) * 0.5,
    );
    let a0 = ((y1 - cyp) / ry).atan2((x1 - cxp) / rx);
    let a1 = ((-y1 - cyp) / ry).atan2((-x1 - cxp) / rx);
    let mut delta = a1 - a0;
    if sweep && delta < 0.0 {
        delta += std::f32::consts::TAU;
    } else if !sweep && delta > 0.0 {
        delta -= std::f32::consts::TAU;
    }
    let steps = ((delta.abs() / 0.2).ceil() as usize).clamp(2, 40);
    for i in 1..=steps {
        let a = a0 + delta * i as f32 / steps as f32;
        let (s, c) = a.sin_cos();
        out.push([
            cos * rx * c - sin * ry * s + cx,
            sin * rx * c + cos * ry * s + cy,
        ]);
    }
}

fn flatten_paths(d: &str, close_ends: bool) -> Vec<Vec<[f32; 2]>> {
    let mut tokens = Tokens {
        s: d.as_bytes(),
        i: 0,
    };
    let mut polys: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut cur: Vec<[f32; 2]> = Vec::new();
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let (mut start_x, mut start_y) = (0.0f32, 0.0f32);
    let (mut cx, mut cy) = (0.0f32, 0.0f32);
    let mut cmd = b'M';
    let mut last = b' ';
    while let Some(next) = tokens.command_or_number() {
        if let Some(c) = next {
            cmd = c;
        }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            b'Z' => {
                if next.is_none() {
                    break;
                }
                if !cur.is_empty() {
                    if close_ends {
                        cur.push([start_x, start_y]);
                    }
                    polys.push(std::mem::take(&mut cur));
                }
                x = start_x;
                y = start_y;
            }
            b'M' => {
                let (Some(a), Some(b)) = (tokens.number(), tokens.number()) else {
                    break;
                };
                if !cur.is_empty() {
                    polys.push(std::mem::take(&mut cur));
                }
                x = a + ox;
                y = b + oy;
                start_x = x;
                start_y = y;
                cur.push([x, y]);
                cmd = if rel { b'l' } else { b'L' };
            }
            b'L' => {
                let (Some(a), Some(b)) = (tokens.number(), tokens.number()) else {
                    break;
                };
                x = a + ox;
                y = b + oy;
                cur.push([x, y]);
            }
            b'H' => {
                let Some(a) = tokens.number() else { break };
                x = a + ox;
                cur.push([x, y]);
            }
            b'V' => {
                let Some(a) = tokens.number() else { break };
                y = a + oy;
                cur.push([x, y]);
            }
            b'C' | b'S' => {
                let smooth = cmd.eq_ignore_ascii_case(&b'S');
                let (x1, y1) = if smooth {
                    if matches!(last.to_ascii_uppercase(), b'C' | b'S') {
                        (2.0 * x - cx, 2.0 * y - cy)
                    } else {
                        (x, y)
                    }
                } else {
                    let (Some(a), Some(b)) = (tokens.number(), tokens.number()) else {
                        break;
                    };
                    (a + ox, b + oy)
                };
                let (Some(a), Some(b), Some(e), Some(f)) = (
                    tokens.number(),
                    tokens.number(),
                    tokens.number(),
                    tokens.number(),
                ) else {
                    break;
                };
                let (x2, y2, ex, ey) = (a + ox, b + oy, e + ox, f + oy);
                for k in 1..=12 {
                    let t = k as f32 / 12.0;
                    let u = 1.0 - t;
                    cur.push([
                        u * u * u * x
                            + 3.0 * u * u * t * x1
                            + 3.0 * u * t * t * x2
                            + t * t * t * ex,
                        u * u * u * y
                            + 3.0 * u * u * t * y1
                            + 3.0 * u * t * t * y2
                            + t * t * t * ey,
                    ]);
                }
                cx = x2;
                cy = y2;
                x = ex;
                y = ey;
            }
            b'Q' | b'T' => {
                let smooth = cmd.eq_ignore_ascii_case(&b'T');
                let (x1, y1) = if smooth {
                    if matches!(last.to_ascii_uppercase(), b'Q' | b'T') {
                        (2.0 * x - cx, 2.0 * y - cy)
                    } else {
                        (x, y)
                    }
                } else {
                    let (Some(a), Some(b)) = (tokens.number(), tokens.number()) else {
                        break;
                    };
                    (a + ox, b + oy)
                };
                let (Some(e), Some(f)) = (tokens.number(), tokens.number()) else {
                    break;
                };
                let (ex, ey) = (e + ox, f + oy);
                for k in 1..=10 {
                    let t = k as f32 / 10.0;
                    let u = 1.0 - t;
                    cur.push([
                        u * u * x + 2.0 * u * t * x1 + t * t * ex,
                        u * u * y + 2.0 * u * t * y1 + t * t * ey,
                    ]);
                }
                cx = x1;
                cy = y1;
                x = ex;
                y = ey;
            }
            b'A' => {
                let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep), Some(e), Some(f)) = (
                    tokens.number(),
                    tokens.number(),
                    tokens.number(),
                    tokens.flag(),
                    tokens.flag(),
                    tokens.number(),
                    tokens.number(),
                ) else {
                    break;
                };
                let (ex, ey) = (e + ox, f + oy);
                arc(&mut cur, [x, y], [ex, ey], rx, ry, rot, large, sweep);
                x = ex;
                y = ey;
            }
            _ => break,
        }
        last = cmd;
    }
    if !cur.is_empty() {
        polys.push(cur);
    }
    polys
}

fn stroke_outline(lines: &[Vec<[f32; 2]>], width: f32) -> Vec<Vec<[f32; 2]>> {
    const ROUND: usize = 16;
    let r = width * 0.5;
    let mut out = Vec::new();
    for line in lines {
        for (i, a) in line.iter().enumerate() {
            out.push(
                (0..ROUND)
                    .map(|k| {
                        let (s, c) =
                            (-(k as f32) / ROUND as f32 * std::f32::consts::TAU).sin_cos();
                        [a[0] + c * r, a[1] + s * r]
                    })
                    .collect(),
            );
            let Some(b) = line.get(i + 1) else {
                continue;
            };
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = dx.hypot(dy);
            if len > 0.0 {
                let (nx, ny) = (-dy / len * r, dx / len * r);
                out.push(vec![
                    [a[0] + nx, a[1] + ny],
                    [b[0] + nx, b[1] + ny],
                    [b[0] - nx, b[1] - ny],
                    [a[0] - nx, a[1] - ny],
                ]);
            }
        }
    }
    out
}

fn coverage(polys: &[Vec<[f32; 2]>], w: usize, h: usize) -> Vec<f32> {
    const LINES: usize = 4;
    let mut cover = vec![0.0f32; w * h];
    let mut crossings: Vec<(f32, i32)> = Vec::new();
    for row in 0..h * LINES {
        let y = (row as f32 + 0.5) / LINES as f32;
        crossings.clear();
        for poly in polys {
            if poly.len() < 2 {
                continue;
            }
            for (i, a) in poly.iter().enumerate() {
                let b = &poly[(i + 1) % poly.len()];
                if (a[1] <= y) != (b[1] <= y) {
                    crossings.push((
                        a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]),
                        if b[1] > a[1] { 1 } else { -1 },
                    ));
                }
            }
        }
        crossings.sort_by(|p, q| p.0.total_cmp(&q.0));
        let line = &mut cover[(row / LINES) * w..(row / LINES + 1) * w];
        let mut winding = 0;
        for pair in crossings.windows(2) {
            winding += pair[0].1;
            if winding == 0 {
                continue;
            }
            let (from, to) = (pair[0].0.max(0.0), pair[1].0.min(w as f32));
            if to <= from {
                continue;
            }
            let x0 = (from.floor().max(0.0) as usize).min(w);
            let x1 = (to.ceil().max(0.0) as usize).min(w);
            for (x, c) in line.iter_mut().enumerate().take(x1).skip(x0) {
                let span = (x as f32 + 1.0).min(to) - (x as f32).max(from);
                *c += span.max(0.0) / LINES as f32;
            }
        }
    }
    cover
}

fn rasterize_layer(icon: &VectorIcon, px: usize) -> Vec<f32> {
    let [vw, vh] = icon.view;
    let [ox, oy] = icon.origin;
    let scale = px as f32 / vw.max(vh).max(1.0);
    let (dx, dy) = (
        (px as f32 - vw * scale) * 0.5 - ox * scale,
        (px as f32 - vh * scale) * 0.5 - oy * scale,
    );
    let mut polys = flatten_paths(icon.d, icon.stroke > 0.0);
    for p in polys.iter_mut().flatten() {
        let x = p[0] * scale + dx;
        *p = [if icon.flip { px as f32 - x } else { x }, p[1] * scale + dy];
    }
    if icon.stroke > 0.0 {
        // Keep thin outline strokes at >= 1.5-2.0 physical px so strokes stay solid and crisp at 100%-150%+ DPI.
        let min_stroke = (px as f32 * 0.10).clamp(1.5, 2.0);
        let stroke_px = (icon.stroke * scale).max(min_stroke);
        polys = stroke_outline(&polys, stroke_px);
    }
    coverage(&polys, px, px)
}

/// Rasterizes an `IconKey` for `preset` into a `px_size x px_size` UNORM premultiplied
/// white-alpha `ColorImage` (4-line analytical scanline coverage, non-zero winding rule).
pub fn rasterize_icon_for_preset(preset: PresetId, key: IconKey, px_size: u32) -> ColorImage {
    let dim = px_size.clamp(1, 128) as usize;
    let (_, resolved) = resolve_icon(preset, key);
    let mut accum = vec![0.0_f32; dim * dim];
    for layer in resolved.as_slice() {
        let layer_cov = rasterize_layer(layer, dim);
        for (dst, src) in accum.iter_mut().zip(layer_cov) {
            let s = src.clamp(0.0, 1.0);
            *dst = 1.0 - (1.0 - *dst) * (1.0 - s);
        }
    }
    let pixels = accum
        .into_iter()
        .map(|c| {
            let a = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
            Color32::from_rgba_premultiplied(a, a, a, a)
        })
        .collect();
    ColorImage {
        size: [dim, dim],
        pixels,
    }
}

/// Rasterizes the fallback Lucide SVG icon for `key` at `px_size`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn rasterize_icon(key: IconKey, px_size: u32) -> ColorImage {
    rasterize_icon_for_preset(PresetId::Fluent, key, px_size)
}

const ICON_ATLAS_INIT_DIM: usize = 256;
const ICON_ATLAS_MAX_W: usize = 1024;
const ICON_ATLAS_MAX_H: usize = 512;
const ICON_ATLAS_PAD: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct AtlasKey {
    preset: Option<PresetId>,
    key: IconKey,
    px_size: u32,
}

#[derive(Clone)]
struct IconAtlas {
    width: usize,
    height: usize,
    cursor_x: usize,
    shelf_y: usize,
    shelf_h: usize,
    last_ppp_bits: u32,
    needs_full_upload: bool,
    entries: HashMap<AtlasKey, [usize; 4]>,
    image: ColorImage,
    handle: Option<TextureHandle>,
}

impl Default for IconAtlas {
    fn default() -> Self {
        Self::new(ICON_ATLAS_INIT_DIM, ICON_ATLAS_INIT_DIM)
    }
}

impl IconAtlas {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            cursor_x: 0,
            shelf_y: 0,
            shelf_h: 0,
            last_ppp_bits: 0,
            needs_full_upload: false,
            entries: HashMap::new(),
            image: ColorImage::new([width, height], Color32::TRANSPARENT),
            handle: None,
        }
    }

    fn uv_for(&self, rect: [usize; 4]) -> Rect {
        let w = self.width as f32;
        let h = self.height as f32;
        Rect::from_min_max(
            pos2(rect[0] as f32 / w, rect[1] as f32 / h),
            pos2(
                (rect[0] + rect[2]) as f32 / w,
                (rect[1] + rect[3]) as f32 / h,
            ),
        )
    }

    fn grow_to_fit(&mut self, min_w: usize, min_h: usize) -> bool {
        let mut next_w = self.width;
        let mut next_h = self.height;
        while next_w < min_w || next_h < min_h {
            if next_w <= next_h && next_w * 2 <= ICON_ATLAS_MAX_W {
                next_w *= 2;
            } else if next_h * 2 <= ICON_ATLAS_MAX_H {
                next_h *= 2;
            } else if next_w * 2 <= ICON_ATLAS_MAX_W {
                next_w *= 2;
            } else {
                return false;
            }
        }
        let mut grown = ColorImage::new([next_w, next_h], Color32::TRANSPARENT);
        for y in 0..self.height {
            let src_row = &self.image.pixels[y * self.width..(y + 1) * self.width];
            let dst_row = &mut grown.pixels[y * next_w..y * next_w + self.width];
            dst_row.copy_from_slice(src_row);
        }
        self.width = next_w;
        self.height = next_h;
        self.image = grown;
        self.needs_full_upload = true;
        true
    }

    fn reset_pack(&mut self) {
        self.cursor_x = 0;
        self.shelf_y = 0;
        self.shelf_h = 0;
        self.entries.clear();
        self.image.pixels.fill(Color32::TRANSPARENT);
        self.needs_full_upload = true;
    }

    fn sync_dpi(&mut self, ppp: f32) {
        let bits = ppp.to_bits();
        if self.last_ppp_bits == 0 {
            self.last_ppp_bits = bits;
        } else if self.last_ppp_bits != bits {
            self.last_ppp_bits = bits;
            self.reset_pack();
        }
    }

    fn get_or_insert(
        &mut self,
        preset: PresetId,
        key: IconKey,
        px_size: u32,
        ctx: Option<&egui::Context>,
    ) -> (Option<TextureId>, Rect) {
        let px_size = px_size.clamp(1, 128);
        let has_override = preset_override(preset, key).is_some();
        let atlas_key = AtlasKey {
            preset: has_override.then_some(preset),
            key,
            px_size,
        };
        if let Some(&rect) = self.entries.get(&atlas_key) {
            let tex_id = if let Some(ctx) = ctx {
                let handle = self.handle.get_or_insert_with(|| {
                    self.needs_full_upload = false;
                    ctx.load_texture(
                        "bong_svg_icon_atlas",
                        self.image.clone(),
                        TextureOptions::LINEAR,
                    )
                });
                if self.needs_full_upload {
                    handle.set(self.image.clone(), TextureOptions::LINEAR);
                    self.needs_full_upload = false;
                }
                Some(handle.id())
            } else {
                self.handle.as_ref().map(TextureHandle::id)
            };
            return (tex_id, self.uv_for(rect));
        }

        let dim = px_size as usize;
        let slot = dim + ICON_ATLAS_PAD * 2;
        if self.cursor_x + slot > self.width {
            self.shelf_y += self.shelf_h;
            self.cursor_x = 0;
            self.shelf_h = 0;
        }
        let mut full_upload = self.needs_full_upload;
        let mut layout_changed = false;
        if self.shelf_y + slot > self.height || slot > self.width {
            let req_w = self.width.max(slot);
            let req_h = self.height.max(self.shelf_y + slot);
            if self.grow_to_fit(req_w, req_h) {
                full_upload = true;
                layout_changed = true;
            } else {
                self.reset_pack();
                full_upload = true;
                layout_changed = true;
            }
        }

        let slot_x = self.cursor_x;
        let slot_y = self.shelf_y;
        self.cursor_x += slot;
        self.shelf_h = self.shelf_h.max(slot);

        let icon = rasterize_icon_for_preset(preset, key, px_size);
        let mut patch = ColorImage::new([slot, slot], Color32::TRANSPARENT);
        for y in 0..dim {
            let src_row = &icon.pixels[y * dim..(y + 1) * dim];
            let patch_off = (y + ICON_ATLAS_PAD) * slot + ICON_ATLAS_PAD;
            patch.pixels[patch_off..patch_off + dim].copy_from_slice(src_row);
            let atlas_off = (slot_y + y + ICON_ATLAS_PAD) * self.width + slot_x + ICON_ATLAS_PAD;
            self.image.pixels[atlas_off..atlas_off + dim].copy_from_slice(src_row);
        }

        let inner_rect = [slot_x + ICON_ATLAS_PAD, slot_y + ICON_ATLAS_PAD, dim, dim];
        self.entries.insert(atlas_key, inner_rect);

        let had_handle = self.handle.is_some();
        let tex_id = ctx.map(|ctx| match self.handle.as_mut() {
            Some(handle) => {
                if full_upload {
                    handle.set(self.image.clone(), TextureOptions::LINEAR);
                } else {
                    handle.set_partial([slot_x, slot_y], patch, TextureOptions::LINEAR);
                }
                self.needs_full_upload = false;
                if layout_changed && had_handle {
                    // Refresh any earlier quads in this frame that sampled UVs before growth/eviction.
                    ctx.request_repaint();
                }
                handle.id()
            }
            None => {
                let handle = ctx.load_texture(
                    "bong_svg_icon_atlas",
                    self.image.clone(),
                    TextureOptions::LINEAR,
                );
                let id = handle.id();
                self.handle = Some(handle);
                self.needs_full_upload = false;
                id
            }
        });
        (tex_id, self.uv_for(inner_rect))
    }
}

fn active_preset_id_key() -> Id {
    Id::new("bong_svg_active_preset")
}

pub fn set_active_preset(ctx: &egui::Context, preset: PresetId) {
    let prev = ctx.data(|d| d.get_temp::<PresetId>(active_preset_id_key()));
    ctx.data_mut(|d| d.insert_temp(active_preset_id_key(), preset));
    if prev.is_some_and(|p| p != preset) {
        let atlas_id = Id::new("bong_svg_icon_atlas");
        if let Some(holder) =
            ctx.data(|d| d.get_temp::<Arc<std::sync::Mutex<IconAtlas>>>(atlas_id))
        {
            let mut atlas = holder.lock().unwrap_or_else(|e| e.into_inner());
            atlas.reset_pack();
        }
    }
}

pub fn active_preset(ctx: &egui::Context) -> PresetId {
    ctx.data(|d| d.get_temp::<PresetId>(active_preset_id_key()))
        .unwrap_or_default()
}

/// Drops the SVG icon atlas GPU handle after D3D11 device loss so icons re-upload on the next frame.
pub fn reset_icon_atlas(ctx: &egui::Context) {
    let atlas_id = Id::new("bong_svg_icon_atlas");
    if let Some(holder) =
        ctx.data(|d| d.get_temp::<Arc<std::sync::Mutex<IconAtlas>>>(atlas_id))
    {
        let mut atlas = holder.lock().unwrap_or_else(|e| e.into_inner());
        atlas.handle = None;
        atlas.needs_full_upload = true;
    }
}

/// Releases both the GPU `TextureHandle` and CPU `ColorImage` backing store of the shared
/// SVG `IconAtlas` on minimize so its memory is reclaimed while hidden and lazily rebuilt
/// on the next visible frame without disturbing `egui`'s font atlas.
pub fn release_icon_atlas(ctx: &egui::Context) {
    let atlas_id = Id::new("bong_svg_icon_atlas");
    if let Some(holder) =
        ctx.data_mut(|d| d.remove_temp::<Arc<std::sync::Mutex<IconAtlas>>>(atlas_id))
    {
        let mut atlas = holder.lock().unwrap_or_else(|e| e.into_inner());
        atlas.handle = None;
        atlas.entries.clear();
        atlas.entries.shrink_to_fit();
        atlas.image = ColorImage::new([0, 0], Color32::TRANSPARENT);
    }
}

fn physical_icon_px(size: f32, ppp: f32) -> u32 {
    (size * ppp).round().clamp(1.0, 128.0) as u32
}

fn snapped_icon_rect(center: Pos2, draw_px: f32, ppp: f32) -> Rect {
    let min_px_x = (center.x * ppp - draw_px * 0.5).round();
    let min_px_y = (center.y * ppp - draw_px * 0.5).round();
    Rect::from_min_max(
        pos2(min_px_x / ppp, min_px_y / ppp),
        pos2((min_px_x + draw_px) / ppp, (min_px_y + draw_px) / ppp),
    )
}

/// Paints a crisp per-preset SVG icon from the shared `IconAtlas` (SRV-only, physical-pixel snapped).
pub fn paint_icon_for_preset(
    painter: &Painter,
    preset: PresetId,
    key: IconKey,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    if !size.is_finite() || size <= 0.0 {
        return;
    }
    if key == IconKey::Tune {
        use crate::ui::m3e::shapes::{MaterialSymbol, paint_material_symbol};
        paint_material_symbol(painter, MaterialSymbol::Tune, center, size, color);
        return;
    }
    let ctx = painter.ctx();
    let ppp = ctx.pixels_per_point().max(1.0);
    let draw_px = (size * ppp).round().max(1.0);
    let px_size = physical_icon_px(size, ppp);
    let atlas_id = Id::new("bong_svg_icon_atlas");
    let holder = ctx.data_mut(|d| {
        Arc::clone(d.get_temp_mut_or_default::<Arc<std::sync::Mutex<IconAtlas>>>(atlas_id))
    });
    let (tex_id, uv_rect) = {
        let mut atlas = holder.lock().unwrap_or_else(|e| e.into_inner());
        atlas.sync_dpi(ppp);
        let (id_opt, uv) = atlas.get_or_insert(preset, key, px_size, Some(ctx));
        (id_opt.expect("ctx provided"), uv)
    };
    let rect = snapped_icon_rect(center, draw_px, ppp);
    painter.image(tex_id, rect, uv_rect, color);
}

/// Paints a crisp SVG icon for the currently active preset via the shared `IconAtlas`.
pub fn paint_icon(
    painter: &Painter,
    key: IconKey,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let preset = active_preset(painter.ctx());
    paint_icon_for_preset(painter, preset, key, center, size, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_vector_rasterizer_renders_all_core_icons_for_all_presets_with_crisp_unorm_alpha() {
        for preset in PresetId::ALL {
            for key in IconKey::ALL_CORE {
                let img = rasterize_icon_for_preset(preset, key, 24);
                assert_eq!(img.size, [24, 24]);
                let lit = img.pixels.iter().filter(|p| p.a() > 0).count();
                assert!(lit > 12, "{preset:?}/{key:?} rendered too few pixels ({lit})");
                assert!(
                    lit < 24 * 24 - 12,
                    "{preset:?}/{key:?} should not fill entire canvas ({lit})"
                );
                assert!(
                    img.pixels
                        .iter()
                        .all(|p| p.r() == p.a() && p.g() == p.a() && p.b() == p.a()),
                    "{preset:?}/{key:?} must preserve UNORM premultiplied white-alpha invariant"
                );
            }
        }

        // Gear center hole must stay empty.
        let gear = rasterize_icon(IconKey::Gear, 24);
        assert_eq!(gear.pixels[12 * 24 + 12].a(), 0);

        // Speaker levels must be visually distinct.
        assert_ne!(
            rasterize_icon(IconKey::SpeakerMuted, 24).pixels,
            rasterize_icon(IconKey::SpeakerLow, 24).pixels
        );
        assert_ne!(
            rasterize_icon(IconKey::SpeakerLow, 24).pixels,
            rasterize_icon(IconKey::SpeakerHigh, 24).pixels
        );

        // Per-preset overrides must differ from Fluent fallback and AppleMusic Prev flips Next.
        assert_ne!(
            rasterize_icon_for_preset(PresetId::AppleMusicRefine, IconKey::Home, 24).pixels,
            rasterize_icon_for_preset(PresetId::Fluent, IconKey::Home, 24).pixels
        );
        assert_ne!(
            rasterize_icon_for_preset(PresetId::AppleMusicRefine, IconKey::UpNext, 24).pixels,
            rasterize_icon_for_preset(PresetId::Fluent, IconKey::UpNext, 24).pixels
        );
        assert_ne!(
            rasterize_icon_for_preset(PresetId::BetterYtm, IconKey::UpNext, 24).pixels,
            rasterize_icon_for_preset(PresetId::Fluent, IconKey::UpNext, 24).pixels
        );
        assert_ne!(
            rasterize_icon_for_preset(PresetId::Spicy, IconKey::UpNext, 24).pixels,
            rasterize_icon_for_preset(PresetId::Fluent, IconKey::UpNext, 24).pixels
        );
        assert_ne!(
            rasterize_icon_for_preset(PresetId::Clarity, IconKey::UpNext, 24).pixels,
            rasterize_icon_for_preset(PresetId::Fluent, IconKey::UpNext, 24).pixels
        );

        let am_prev = rasterize_icon_for_preset(PresetId::AppleMusicRefine, IconKey::Prev, 24);
        let am_next = rasterize_icon_for_preset(PresetId::AppleMusicRefine, IconKey::Next, 24);
        assert_ne!(am_prev.pixels, am_next.pixels);
        assert_eq!(am_prev.pixels[12 * 24 + 5], am_next.pixels[12 * 24 + 18]);
    }

    #[test]
    fn svg_parser_supports_compact_numbers_implicit_lines_holes_and_arcs() {
        let polys = flatten_paths("M1-1.5.5 2zm1 1h1v1z", false);
        assert_eq!(polys.len(), 2);
        assert_eq!(polys[0], vec![[1.0, -1.5], [0.5, 2.0]]);

        let arc_polys = flatten_paths("M0 5A5 5 0 0 1 10 5Z", false);
        let last = arc_polys[0].last().unwrap();
        assert!((last[0] - 10.0).abs() < 0.01 && (last[1] - 5.0).abs() < 0.01);
        assert!(arc_polys[0].iter().any(|p| p[1] < 0.5));

        let hole = rasterize_layer(
            &VectorIcon::filled([10.0, 10.0], "M0 0H10V10H0ZM3 3V7H7V3Z"),
            10,
        );
        assert_eq!(hole[0], 1.0);
        assert_eq!(hole[55], 0.0);
    }

    #[test]
    fn vector_icon_atlas_packs_all_presets_within_512x512_without_overlap() {
        let mut atlas = IconAtlas::new(64, 64);
        for preset in PresetId::ALL {
            for key in IconKey::ALL_CORE {
                let (_, uv) = atlas.get_or_insert(preset, key, 24, None);
                assert!(uv.min.x > 0.0 && uv.min.y > 0.0);
                assert!(uv.max.x < 1.0 && uv.max.y < 1.0);
                assert!(uv.width() > 0.0 && uv.height() > 0.0);
                let (_, uv_again) = atlas.get_or_insert(preset, key, 24, None);
                assert_eq!(uv, uv_again);
            }
        }
        assert!(atlas.width <= 512 && atlas.height <= 512);

        let px_rects: Vec<Rect> = atlas
            .entries
            .values()
            .map(|&r| {
                Rect::from_min_size(
                    pos2((r[0] - ICON_ATLAS_PAD) as f32, (r[1] - ICON_ATLAS_PAD) as f32),
                    egui::vec2(
                        (r[2] + ICON_ATLAS_PAD * 2) as f32,
                        (r[3] + ICON_ATLAS_PAD * 2) as f32,
                    ),
                )
            })
            .collect();
        for i in 0..px_rects.len() {
            for j in (i + 1)..px_rects.len() {
                assert!(
                    !px_rects[i].intersect(px_rects[j]).is_positive(),
                    "atlas slots {i} ({:?}) and {j} ({:?}) overlap",
                    px_rects[i],
                    px_rects[j],
                );
            }
        }

        // Verify live egui Context sharing across preset switches: 1 shared TextureId & clean rebuilds.
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(240.0, 100.0));
        for preset in PresetId::ALL {
            set_active_preset(&ctx, preset);
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    let p = ctx.layer_painter(egui::LayerId::background());
                    paint_icon(&p, IconKey::Home, pos2(30.0, 50.0), 21.0, Color32::WHITE);
                    paint_icon(&p, IconKey::Explore, pos2(80.0, 50.0), 21.0, Color32::WHITE);
                    paint_icon(&p, IconKey::Library, pos2(130.0, 50.0), 21.0, Color32::WHITE);
                    paint_icon(&p, IconKey::UpNext, pos2(180.0, 50.0), 20.0, Color32::WHITE);
                },
            );
            let tex_ids: std::collections::HashSet<_> = out
                .shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    egui::Shape::Mesh(m) => Some(m.texture_id),
                    _ => None,
                })
                .collect();
            assert_eq!(
                tex_ids.len(),
                1,
                "{preset:?}: all SVG icons must batch onto 1 shared TextureId"
            );
        }
        let atlas_id = Id::new("bong_svg_icon_atlas");
        let holder = ctx
            .data(|d| d.get_temp::<Arc<std::sync::Mutex<IconAtlas>>>(atlas_id))
            .expect("icon atlas present");
        let guard = holder.lock().unwrap();
        assert!(guard.width <= ICON_ATLAS_MAX_W && guard.height <= ICON_ATLAS_MAX_H);
        assert!(guard.entries.len() <= 8, "preset switches should evict stale entries");
    }

    #[test]
    fn high_dpi_rasterization_produces_distinct_physical_tiles_solid_strokes_and_snapped_rects() {
        const STROKE_ICONS: [IconKey; 17] = [
            IconKey::Home,
            IconKey::Explore,
            IconKey::Library,
            IconKey::Search,
            IconKey::Hamburger,
            IconKey::Reload,
            IconKey::Shuffle,
            IconKey::Repeat,
            IconKey::RepeatOne,
            IconKey::UpNext,
            IconKey::HeartOutline,
            IconKey::Trash,
            IconKey::Close,
            IconKey::ChevronDown,
            IconKey::ChevronUp,
            IconKey::FullscreenEnter,
            IconKey::FullscreenExit,
        ];

        for logical_size in [18.0_f32, 20.0, 21.0] {
            let px_125 = physical_icon_px(logical_size, 1.25);
            let px_150 = physical_icon_px(logical_size, 1.5);
            assert_eq!(px_125, (logical_size * 1.25).round() as u32);
            assert_eq!(px_150, (logical_size * 1.5).round() as u32);
            assert_ne!(
                px_125, px_150,
                "1.25x and 1.5x DPI must rasterize distinct physical pixel dimensions"
            );
        }

        let mut atlas = IconAtlas::default();
        for key in STROKE_ICONS {
            let px_125 = physical_icon_px(18.0, 1.25);
            let px_150 = physical_icon_px(18.0, 1.5);
            let (_, uv_125) = atlas.get_or_insert(PresetId::Fluent, key, px_125, None);
            let (_, uv_150) = atlas.get_or_insert(PresetId::Fluent, key, px_150, None);
            assert_ne!(uv_125, uv_150, "{key:?} must get distinct atlas slots at 1.25x vs 1.5x");

            for px in [px_125, px_150] {
                let img = rasterize_icon_for_preset(PresetId::Fluent, key, px);
                assert_eq!(img.size, [px as usize, px as usize]);
                let peak_a = img.pixels.iter().map(|p| p.a()).max().unwrap_or(0);
                assert!(
                    peak_a >= 245,
                    "{key:?} at {px}px must have solid stroke peak alpha >= 245, got {peak_a}"
                );
                assert!(
                    img.pixels
                        .iter()
                        .all(|p| p.r() == p.a() && p.g() == p.a() && p.b() == p.a()),
                    "{key:?} at {px}px must keep premultiplied UNORM white-alpha"
                );
            }
        }
        // Verify 1px transparent gutter stays clear around every packed tile.
        for &[rx, ry, rw, rh] in atlas.entries.values() {
            for x in (rx - 1)..=(rx + rw) {
                assert_eq!(atlas.image.pixels[(ry - 1) * atlas.width + x].a(), 0);
                assert_eq!(atlas.image.pixels[(ry + rh) * atlas.width + x].a(), 0);
            }
            for y in (ry - 1)..=(ry + rh) {
                assert_eq!(atlas.image.pixels[y * atlas.width + (rx - 1)].a(), 0);
                assert_eq!(atlas.image.pixels[y * atlas.width + (rx + rw)].a(), 0);
            }
        }

        // Verify live paint snaps destination quad to exact physical pixels and rebuilds on DPI change.
        let ctx = egui::Context::default();
        set_active_preset(&ctx, PresetId::BetterYtm);
        for ppp in [1.25_f32, 1.5_f32] {
            let mut raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(200.0, 100.0))),
                ..Default::default()
            };
            raw.viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(ppp);
            let out = ctx.run(raw, |ctx| {
                let p = ctx.layer_painter(egui::LayerId::background());
                paint_icon(&p, IconKey::Explore, pos2(41.3, 37.7), 20.0, Color32::WHITE);
            });
            let mesh = out
                .shapes
                .iter()
                .find_map(|cs| match &cs.shape {
                    egui::Shape::Mesh(m) => Some(m),
                    _ => None,
                })
                .expect("icon mesh emitted");
            let bounds = mesh.calc_bounds();
            let expected_px = physical_icon_px(20.0, ppp) as f32;
            for coord in [bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y] {
                let phys = coord * ppp;
                assert!(
                    (phys - phys.round()).abs() < 1e-3,
                    "coord {coord} at ppp={ppp} not snapped to physical pixel ({phys})"
                );
            }
            assert!((bounds.width() * ppp - expected_px).abs() < 1e-3);
            assert!((bounds.height() * ppp - expected_px).abs() < 1e-3);
        }
    }

    #[test]
    fn explore_and_library_and_sidebar_nav_icons_are_distinct_across_all_presets() {
        for preset in PresetId::ALL {
            for px in [21_u32, 26, 32] {
                let home = rasterize_icon_for_preset(preset, IconKey::Home, px);
                let explore = rasterize_icon_for_preset(preset, IconKey::Explore, px);
                let library = rasterize_icon_for_preset(preset, IconKey::Library, px);
                let settings = rasterize_icon_for_preset(preset, IconKey::Gear, px);

                assert_ne!(
                    explore.pixels, library.pixels,
                    "{preset:?} at {px}px: Explore and Library must render distinct glyphs"
                );
                assert_ne!(home.pixels, explore.pixels, "{preset:?} Home == Explore");
                assert_ne!(home.pixels, library.pixels, "{preset:?} Home == Library");
                assert_ne!(home.pixels, settings.pixels, "{preset:?} Home == Gear");
                assert_ne!(explore.pixels, settings.pixels, "{preset:?} Explore == Gear");
                assert_ne!(library.pixels, settings.pixels, "{preset:?} Library == Gear");

                // Compass center needle crosses center; Gear center hole stays empty.
                let mid = (px as usize / 2) * (px as usize) + (px as usize / 2);
                assert!(
                    explore.pixels[mid].a() >= 200,
                    "{preset:?} Explore compass needle should cover center at {px}px"
                );
                assert_eq!(
                    settings.pixels[mid].a(),
                    0,
                    "{preset:?} Gear center hole should stay empty at {px}px"
                );
            }
        }
    }

    #[test]
    fn release_icon_atlas_frees_gpu_texture_and_cpu_image_and_rebuilds_cleanly() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(200.0, 100.0));
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let p = ctx.layer_painter(egui::LayerId::background());
                paint_icon(&p, IconKey::Home, pos2(40.0, 50.0), 20.0, Color32::WHITE);
            },
        );
        // Drain initial creation delta.
        let _ = ctx.tex_manager().write().take_delta();

        let atlas_id = Id::new("bong_svg_icon_atlas");
        assert!(
            ctx.data(|d| d.get_temp::<Arc<std::sync::Mutex<IconAtlas>>>(atlas_id))
                .is_some()
        );

        release_icon_atlas(&ctx);
        assert!(
            ctx.data(|d| d.get_temp::<Arc<std::sync::Mutex<IconAtlas>>>(atlas_id))
                .is_none()
        );
        let delta = ctx.tex_manager().write().take_delta();
        assert_eq!(
            delta.free.len(),
            1,
            "releasing IconAtlas must enqueue its GPU texture free"
        );

        // Next visible frame lazily rebuilds a valid atlas and emits an icon mesh.
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let p = ctx.layer_painter(egui::LayerId::background());
                paint_icon(&p, IconKey::Home, pos2(40.0, 50.0), 20.0, Color32::WHITE);
            },
        );
        assert!(
            out.shapes
                .iter()
                .any(|cs| matches!(&cs.shape, egui::Shape::Mesh(_))),
            "rebuilt IconAtlas must emit textured icon mesh on restore"
        );
    }

    #[test]
    fn m3e_nav_filled_icons_have_more_ink_than_bold_outlines() {
        let pairs = [
            (IconKey::NavVibeOutline, IconKey::NavVibeFilled),
            (IconKey::NavHomeOutline, IconKey::NavHomeFilled),
            (IconKey::NavExploreOutline, IconKey::NavExploreFilled),
            (IconKey::NavLibraryOutline, IconKey::NavLibraryFilled),
        ];
        for (outline, filled) in pairs {
            let ink = |key| -> u64 {
                rasterize_icon_for_preset(PresetId::Fluent, key, 32)
                    .pixels
                    .iter()
                    .map(|p| u64::from(p.a()))
                    .sum()
            };
            let o = ink(outline);
            let f = ink(filled);
            assert!(o > 0, "{outline:?} must rasterize non-zero ink");
            assert!(f > o, "{filled:?} ({f}) must be heavier than {outline:?} ({o})");
        }
    }

    #[test]
    fn palette_and_clock_icons_are_in_all_core_and_rasterize_distinctly() {
        assert!(IconKey::ALL_CORE.contains(&IconKey::Palette));
        assert!(IconKey::ALL_CORE.contains(&IconKey::Clock));
        let palette = rasterize_icon_for_preset(PresetId::Fluent, IconKey::Palette, 32);
        let clock = rasterize_icon_for_preset(PresetId::Fluent, IconKey::Clock, 32);
        let layers = rasterize_icon_for_preset(PresetId::Fluent, IconKey::Layers, 32);
        let bento = rasterize_icon_for_preset(PresetId::Fluent, IconKey::BentoGrid, 32);
        let ink = |img: &ColorImage| -> u64 { img.pixels.iter().map(|p| u64::from(p.a())).sum() };
        assert!(ink(&palette) > 0 && ink(&clock) > 0);
        assert_ne!(palette.pixels, clock.pixels);
        assert_ne!(palette.pixels, layers.pixels);
        assert_ne!(clock.pixels, bento.pixels);
    }
}
