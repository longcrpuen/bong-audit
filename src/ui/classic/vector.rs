//! Zero-dependency `24x24` SVG path rasterizer (modeled on `ytm-rs/src/ui/vector.rs`)
//! caching 1 premultiplied-alpha `TextureHandle` per `(IconKey, px_size)`.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{
    Color32, ColorImage, Id, Painter, Pos2, Rect, TextureHandle, TextureId, TextureOptions, pos2,
};

use crate::ui::classic::preset::PresetId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconKey {
    Gear,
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
    Library,
    Search,
    Artist,
    Play,
    PlayOutline,
    PauseOutline,
    Prev,
    Next,
    Shuffle,
    Repeat,
    RepeatOne,
    QueueDefault,
    QueueBetterYtm,
    QueueSpicy,
    QueueClarity,
    Hamburger,
    Close,
    Trash,
    ChevronUp,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    BackArrow,
    Reload,
    MusicNote,
    UserSilhouette,
}

#[derive(Clone, Copy)]
enum PaintMode {
    Fill,
    Stroke(f32),
}

#[derive(Clone, Copy)]
struct SvgLayer {
    path: &'static str,
    mode: PaintMode,
}

pub fn queue_icon_for_preset(preset: PresetId) -> IconKey {
    match preset {
        PresetId::BetterYtm => IconKey::QueueBetterYtm,
        PresetId::Spicy => IconKey::QueueSpicy,
        PresetId::Clarity => IconKey::QueueClarity,
        _ => IconKey::QueueDefault,
    }
}

fn lucide_glyph(key: IconKey) -> Option<char> {
    match key {
        IconKey::Gear => Some('\u{e154}'),
        IconKey::SpeakerMuted => Some('\u{e1ac}'),
        IconKey::SpeakerLow => Some('\u{e1aa}'),
        IconKey::SpeakerHigh => Some('\u{e1ab}'),
        IconKey::HeartOutline => Some('\u{e0f2}'),
        IconKey::MoreVert => Some('\u{e0b7}'),
        IconKey::MoreHoriz
        | IconKey::FullscreenEnter
        | IconKey::FullscreenExit => None,
        IconKey::Home => Some('\u{e0f5}'),
        IconKey::Explore => Some('\u{e09b}'),
        IconKey::Library => Some('\u{e100}'),
        IconKey::Search => Some('\u{e151}'),
        IconKey::Artist | IconKey::UserSilhouette => Some('\u{e19f}'),
        IconKey::Prev => Some('\u{e15f}'),
        IconKey::Next => Some('\u{e160}'),
        IconKey::Shuffle => Some('\u{e15e}'),
        IconKey::Repeat => Some('\u{e146}'),
        IconKey::RepeatOne => Some('\u{e1fd}'),
        IconKey::QueueDefault => Some('\u{e2e0}'),
        IconKey::Close => Some('\u{e1b2}'),
        IconKey::ChevronUp => Some('\u{e070}'),
        IconKey::ChevronDown => Some('\u{e06d}'),
        IconKey::ChevronLeft => Some('\u{e06e}'),
        IconKey::ChevronRight => Some('\u{e06f}'),
        IconKey::MusicNote => Some('\u{e122}'),
        IconKey::PlayOutline => Some('\u{e13c}'),
        IconKey::PauseOutline => Some('\u{e12e}'),
        IconKey::Play
        | IconKey::HeartFilled
        | IconKey::Hamburger
        | IconKey::BackArrow
        | IconKey::Reload
        | IconKey::Trash
        | IconKey::QueueBetterYtm
        | IconKey::QueueSpicy
        | IconKey::QueueClarity => None,
    }
}

fn layers_for(key: IconKey) -> &'static [SvgLayer] {
    match key {
        IconKey::Gear => &[
            SvgLayer {
                path: "M 19.14 12.94 C 19.18 12.64 19.2 12.33 19.2 12 C 19.2 11.68 19.18 11.36 19.13 11.06 L 21.16 9.48 C 21.34 9.34 21.39 9.07 21.28 8.86 L 19.36 5.54 C 19.24 5.33 18.99 5.26 18.77 5.33 L 16.38 6.29 C 15.88 5.91 15.35 5.59 14.76 5.35 L 14.4 2.81 C 14.36 2.57 14.16 2.4 13.92 2.4 L 10.08 2.4 C 9.84 2.4 9.65 2.57 9.61 2.81 L 9.25 5.35 C 8.66 5.59 8.12 5.92 7.63 6.29 L 5.24 5.33 C 5.02 5.25 4.77 5.33 4.65 5.54 L 2.74 8.86 C 2.62 9.08 2.66 9.34 2.86 9.48 L 4.89 11.06 C 4.84 11.36 4.8 11.69 4.8 12 C 4.8 12.31 4.82 12.64 4.87 12.94 L 2.84 14.52 C 2.66 14.66 2.61 14.93 2.72 15.14 L 4.64 18.46 C 4.76 18.67 5.01 18.74 5.23 18.67 L 7.62 17.71 C 8.12 18.09 8.65 18.41 9.24 18.65 L 9.6 21.19 C 9.65 21.43 9.84 21.6 10.08 21.6 L 13.92 21.6 C 14.16 21.6 14.36 21.43 14.39 21.19 L 14.75 18.65 C 15.34 18.41 15.88 18.09 16.37 17.71 L 18.76 18.67 C 18.98 18.75 19.23 18.67 19.35 18.46 L 21.27 15.14 C 21.39 14.92 21.34 14.66 21.15 14.52 Z M 12 15.6 A 3.6 3.6 0 1 1 12 8.4 A 3.6 3.6 0 1 1 12 15.6 Z",
                mode: PaintMode::Fill,
            },
        ],
        IconKey::SpeakerMuted => &[
            SvgLayer {
                path: "M 3 9.5 L 7.2 9.5 L 12 5 L 12 19 L 7.2 14.5 L 3 14.5 Z",
                mode: PaintMode::Fill,
            },
            SvgLayer {
                path: "M 15.5 9 L 20.5 15 M 20.5 9 L 15.5 15",
                mode: PaintMode::Stroke(1.9),
            },
        ],
        IconKey::SpeakerLow => &[
            SvgLayer {
                path: "M 3 9.5 L 7.2 9.5 L 12 5 L 12 19 L 7.2 14.5 L 3 14.5 Z",
                mode: PaintMode::Fill,
            },
            SvgLayer {
                path: "M 15.5 8.5 Q 18.2 12 15.5 15.5",
                mode: PaintMode::Stroke(1.85),
            },
        ],
        IconKey::SpeakerHigh => &[
            SvgLayer {
                path: "M 3 9.5 L 7.2 9.5 L 12 5 L 12 19 L 7.2 14.5 L 3 14.5 Z",
                mode: PaintMode::Fill,
            },
            SvgLayer {
                path: "M 15 8.8 Q 17.4 12 15 15.2 M 18 6 Q 22 12 18 18",
                mode: PaintMode::Stroke(1.85),
            },
        ],
        IconKey::HeartOutline => &[SvgLayer {
            path: "M 12 20.4 C 12 20.4 3.5 14.6 3.5 8.6 C 3.5 5.6 5.9 3.6 8.5 3.6 C 10.2 3.6 11.4 4.5 12 5.6 C 12.6 4.5 13.8 3.6 15.5 3.6 C 18.1 3.6 20.5 5.6 20.5 8.6 C 20.5 14.6 12 20.4 12 20.4 Z",
            mode: PaintMode::Stroke(1.9),
        }],
        IconKey::HeartFilled => &[SvgLayer {
            path: "M 12 21.1 C 12 21.1 3.2 15.1 3.2 8.7 C 3.2 5.4 5.8 3.2 8.6 3.2 C 10.3 3.2 11.5 4.2 12 5.4 C 12.5 4.2 13.7 3.2 15.4 3.2 C 18.2 3.2 20.8 5.4 20.8 8.7 C 20.8 15.1 12 21.1 12 21.1 Z",
            mode: PaintMode::Fill,
        }],
        IconKey::MoreVert => &[
            SvgLayer {
                path: "M 12 5 A 1.75 1.75 0 1 1 12 8.5 A 1.75 1.75 0 1 1 12 5 Z",
                mode: PaintMode::Fill,
            },
            SvgLayer {
                path: "M 12 10.25 A 1.75 1.75 0 1 1 12 13.75 A 1.75 1.75 0 1 1 12 10.25 Z",
                mode: PaintMode::Fill,
            },
            SvgLayer {
                path: "M 12 15.5 A 1.75 1.75 0 1 1 12 19 A 1.75 1.75 0 1 1 12 15.5 Z",
                mode: PaintMode::Fill,
            },
        ],
        IconKey::MoreHoriz => &[
            SvgLayer {
                path: "M 6 10.25 A 1.75 1.75 0 1 1 6 13.75 A 1.75 1.75 0 1 1 6 10.25 Z",
                mode: PaintMode::Fill,
            },
            SvgLayer {
                path: "M 12 10.25 A 1.75 1.75 0 1 1 12 13.75 A 1.75 1.75 0 1 1 12 10.25 Z",
                mode: PaintMode::Fill,
            },
            SvgLayer {
                path: "M 18 10.25 A 1.75 1.75 0 1 1 18 13.75 A 1.75 1.75 0 1 1 18 10.25 Z",
                mode: PaintMode::Fill,
            },
        ],
        IconKey::FullscreenEnter => &[SvgLayer {
            path: "M 4 9 L 4 4 L 9 4 M 15 4 L 20 4 L 20 9 M 20 15 L 20 20 L 15 20 M 9 20 L 4 20 L 4 15",
            mode: PaintMode::Stroke(1.9),
        }],
        IconKey::FullscreenExit => &[SvgLayer {
            path: "M 9 4 L 9 9 L 4 9 M 15 4 L 15 9 L 20 9 M 15 20 L 15 15 L 20 15 M 9 20 L 9 15 L 4 15",
            mode: PaintMode::Stroke(1.9),
        }],
        IconKey::Home => &[SvgLayer {
            path: "M 3 10.5 L 12 3.5 L 21 10.5 M 5.5 9.5 L 5.5 20 L 10 20 L 10 14 L 14 14 L 14 20 L 18.5 20 L 18.5 9.5",
            mode: PaintMode::Stroke(1.9),
        }],
        IconKey::Explore => &[
            SvgLayer {
                path: "M 12 3 A 9 9 0 1 1 12 21 A 9 9 0 1 1 12 3 Z",
                mode: PaintMode::Stroke(1.85),
            },
            SvgLayer {
                path: "M 15.8 8.2 L 13.4 13.4 L 8.2 15.8 L 10.6 10.6 Z",
                mode: PaintMode::Fill,
            },
        ],
        IconKey::Library => &[
            SvgLayer {
                path: "M 4.5 6.5 A 1.4 1.4 0 1 1 4.5 9.3 A 1.4 1.4 0 1 1 4.5 6.5 Z M 4.5 11.6 A 1.4 1.4 0 1 1 4.5 14.4 A 1.4 1.4 0 1 1 4.5 11.6 Z M 4.5 16.7 A 1.4 1.4 0 1 1 4.5 19.5 A 1.4 1.4 0 1 1 4.5 16.7 Z",
                mode: PaintMode::Fill,
            },
            SvgLayer {
                path: "M 9 7.9 L 20.5 7.9 M 9 13 L 20.5 13 M 9 18.1 L 20.5 18.1",
                mode: PaintMode::Stroke(1.9),
            },
        ],
        IconKey::Search => &[
            SvgLayer {
                path: "M 10.5 4 A 6.5 6.5 0 1 1 10.5 17 A 6.5 6.5 0 1 1 10.5 4 Z",
                mode: PaintMode::Stroke(1.95),
            },
            SvgLayer {
                path: "M 15.4 15.4 L 20.5 20.5",
                mode: PaintMode::Stroke(2.1),
            },
        ],
        IconKey::Artist => &[
            SvgLayer {
                path: "M 12 4.2 A 3.8 3.8 0 1 1 12 11.8 A 3.8 3.8 0 1 1 12 4.2 Z",
                mode: PaintMode::Stroke(1.9),
            },
            SvgLayer {
                path: "M 5 19.8 C 5 15.8 8.1 14 12 14 C 15.9 14 19 15.8 19 19.8",
                mode: PaintMode::Stroke(1.9),
            },
        ],
        IconKey::Play => &[SvgLayer {
            path: "M 6.8 4.4 L 19.6 12 L 6.8 19.6 Z",
            mode: PaintMode::Fill,
        }],
        IconKey::PlayOutline | IconKey::PauseOutline => &[],
        IconKey::Prev => &[SvgLayer {
            path: "M 5.5 5.5 L 8 5.5 L 8 18.5 L 5.5 18.5 Z M 18.5 5.5 L 9.5 12 L 18.5 18.5 Z",
            mode: PaintMode::Fill,
        }],
        IconKey::Next => &[SvgLayer {
            path: "M 5.5 5.5 L 14.5 12 L 5.5 18.5 Z M 16 5.5 L 18.5 5.5 L 18.5 18.5 L 16 18.5 Z",
            mode: PaintMode::Fill,
        }],
        IconKey::Shuffle => &[
            SvgLayer {
                path: "M 3 7 L 7.8 7 L 15.2 17 L 20.5 17 M 3 17 L 7.8 17 L 15.2 7 L 20.5 7",
                mode: PaintMode::Stroke(1.85),
            },
            SvgLayer {
                path: "M 17.5 4.4 L 21.2 7 L 17.5 9.6 Z M 17.5 14.4 L 21.2 17 L 17.5 19.6 Z",
                mode: PaintMode::Fill,
            },
        ],
        IconKey::Repeat => &[
            SvgLayer {
                path: "M 17.2 6.8 L 6.8 6.8 C 5.1 6.8 4 7.9 4 9.6 L 4 12 M 6.8 17.2 L 17.2 17.2 C 18.9 17.2 20 16.1 20 14.4 L 20 12",
                mode: PaintMode::Stroke(1.85),
            },
            SvgLayer {
                path: "M 15.6 4.1 L 19.4 6.8 L 15.6 9.5 Z M 8.4 14.5 L 4.6 17.2 L 8.4 19.9 Z",
                mode: PaintMode::Fill,
            },
        ],
        IconKey::RepeatOne => &[
            SvgLayer {
                path: "M 17.2 6.8 L 6.8 6.8 C 5.1 6.8 4 7.9 4 9.6 L 4 12 M 6.8 17.2 L 17.2 17.2 C 18.9 17.2 20 16.1 20 14.4 L 20 12",
                mode: PaintMode::Stroke(1.85),
            },
            SvgLayer {
                path: "M 15.6 4.1 L 19.4 6.8 L 15.6 9.5 Z M 8.4 14.5 L 4.6 17.2 L 8.4 19.9 Z",
                mode: PaintMode::Fill,
            },
            SvgLayer {
                path: "M 10.7 10.1 L 12.4 9.2 L 12.4 15.2",
                mode: PaintMode::Stroke(1.85),
            },
        ],
        IconKey::QueueDefault => &[
            SvgLayer {
                path: "M 3.5 6.5 L 20.5 6.5 M 3.5 12 L 20.5 12 M 3.5 17.5 L 12.5 17.5",
                mode: PaintMode::Stroke(1.9),
            },
            SvgLayer {
                path: "M 15.5 14.6 L 20.5 17.6 L 15.5 20.6 Z",
                mode: PaintMode::Fill,
            },
        ],
        IconKey::QueueBetterYtm => &[
            SvgLayer {
                path: "M 3.5 7 L 19 7 M 3.5 12 L 19 12 M 3.5 17 L 13 17",
                mode: PaintMode::Stroke(2.0),
            },
            SvgLayer {
                path: "M 16 14.4 L 21 17.2 L 16 20 Z",
                mode: PaintMode::Fill,
            },
        ],
        IconKey::QueueSpicy => &[
            SvgLayer {
                path: "M 4 6 L 18 6 M 4 11.5 L 18 11.5 M 4 17 L 11 17",
                mode: PaintMode::Stroke(2.1),
            },
            SvgLayer {
                path: "M 14.5 14.2 A 4.2 4.2 0 1 1 14.5 22.6 A 4.2 4.2 0 1 1 14.5 14.2 Z",
                mode: PaintMode::Stroke(1.7),
            },
            SvgLayer {
                path: "M 13.6 16.8 L 16.5 18.4 L 13.6 20 Z",
                mode: PaintMode::Fill,
            },
        ],
        IconKey::QueueClarity => &[
            SvgLayer {
                path: "M 4 5.5 L 20 5.5 L 20 8.5 L 4 8.5 Z",
                mode: PaintMode::Stroke(1.65),
            },
            SvgLayer {
                path: "M 4 12.5 L 14.5 12.5 M 4 17.5 L 14.5 17.5",
                mode: PaintMode::Stroke(1.85),
            },
            SvgLayer {
                path: "M 17 12.2 L 21.2 15 L 17 17.8 Z",
                mode: PaintMode::Fill,
            },
        ],
        IconKey::Hamburger => &[SvgLayer {
            path: "M 4 6.5 L 20 6.5 M 4 12 L 20 12 M 4 17.5 L 20 17.5",
            mode: PaintMode::Stroke(2.0),
        }],
        IconKey::Close => &[SvgLayer {
            path: "M 6 6 L 18 18 M 18 6 L 6 18",
            mode: PaintMode::Stroke(2.0),
        }],
        IconKey::Trash => &[SvgLayer {
            path: "M 3 6 L 21 6 M 19 6 L 19 20 C 19 21 18 22 17 22 L 7 22 C 6 22 5 21 5 20 L 5 6 M 8 6 L 8 4 C 8 3 9 2 10 2 L 14 2 C 15 2 16 3 16 4 L 16 6 M 10 11 L 10 17 M 14 11 L 14 17",
            mode: PaintMode::Stroke(1.9),
        }],
        IconKey::ChevronUp => &[SvgLayer {
            path: "M 5.5 15 L 12 8.5 L 18.5 15",
            mode: PaintMode::Stroke(2.1),
        }],
        IconKey::ChevronDown => &[SvgLayer {
            path: "M 5.5 9 L 12 15.5 L 18.5 9",
            mode: PaintMode::Stroke(2.1),
        }],
        IconKey::ChevronLeft => &[SvgLayer {
            path: "M 14.5 5.5 L 8 12 L 14.5 18.5",
            mode: PaintMode::Stroke(2.1),
        }],
        IconKey::ChevronRight => &[SvgLayer {
            path: "M 9.5 5.5 L 16 12 L 9.5 18.5",
            mode: PaintMode::Stroke(2.1),
        }],
        IconKey::BackArrow => &[SvgLayer {
            path: "M 19.5 12 L 5 12 M 11 6 L 5 12 L 11 18",
            mode: PaintMode::Stroke(2.0),
        }],
        IconKey::Reload => &[
            SvgLayer {
                path: "M 21 12 A 9 9 0 1 1 12 3 C 14.52 3 16.93 4 18.74 5.74 L 21 8",
                mode: PaintMode::Stroke(1.9),
            },
            SvgLayer {
                path: "M 21 3 L 21 8 L 16 8",
                mode: PaintMode::Stroke(1.9),
            },
        ],
        IconKey::MusicNote => &[
            SvgLayer {
                path: "M 8.5 14.5 A 3 3 0 1 1 8.5 20.5 A 3 3 0 1 1 8.5 14.5 Z",
                mode: PaintMode::Fill,
            },
            SvgLayer {
                path: "M 10.6 17.2 L 10.6 5.2 L 18.5 8.5",
                mode: PaintMode::Stroke(2.2),
            },
        ],
        IconKey::UserSilhouette => &[
            SvgLayer {
                path: "M 12 4.6 A 3.6 3.6 0 1 1 12 11.8 A 3.6 3.6 0 1 1 12 4.6 Z",
                mode: PaintMode::Fill,
            },
            SvgLayer {
                path: "M 5.2 19.6 C 5.6 15.2 8.4 13.4 12 13.4 C 15.6 13.4 18.4 15.2 18.8 19.6 Z",
                mode: PaintMode::Fill,
            },
        ],
    }
}

#[derive(Clone, Copy)]
struct Seg {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

struct PathParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> PathParser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws_comma(&mut self) {
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b.is_ascii_whitespace() || b == b',' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek_cmd(&mut self) -> Option<u8> {
        self.skip_ws_comma();
        let &b = self.bytes.get(self.pos)?;
        if b.is_ascii_alphabetic() {
            self.pos += 1;
            Some(b)
        } else {
            None
        }
    }

    fn next_num(&mut self) -> Option<f32> {
        self.skip_ws_comma();
        let start = self.pos;
        if matches!(self.bytes.get(self.pos), Some(b'+' | b'-')) {
            self.pos += 1;
        }
        let mut saw_digit = false;
        while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
            saw_digit = true;
            self.pos += 1;
        }
        if matches!(self.bytes.get(self.pos), Some(b'.')) {
            self.pos += 1;
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                saw_digit = true;
                self.pos += 1;
            }
        }
        if !saw_digit {
            self.pos = start;
            return None;
        }
        std::str::from_utf8(&self.bytes[start..self.pos])
            .ok()
            .and_then(|s| s.parse::<f32>().ok())
    }

    fn next_flag(&mut self) -> Option<bool> {
        self.skip_ws_comma();
        match self.bytes.get(self.pos) {
            Some(b'0') => {
                self.pos += 1;
                Some(false)
            }
            Some(b'1') => {
                self.pos += 1;
                Some(true)
            }
            _ => None,
        }
    }
}

fn push_cubic(
    segs: &mut Vec<Seg>,
    p0: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    p3: [f32; 2],
) {
    const STEPS: usize = 12;
    let mut prev = p0;
    for i in 1..=STEPS {
        let t = i as f32 / STEPS as f32;
        let u = 1.0 - t;
        let x = u * u * u * p0[0]
            + 3.0 * u * u * t * p1[0]
            + 3.0 * u * t * t * p2[0]
            + t * t * t * p3[0];
        let y = u * u * u * p0[1]
            + 3.0 * u * u * t * p1[1]
            + 3.0 * u * t * t * p2[1]
            + t * t * t * p3[1];
        segs.push(Seg {
            x0: prev[0],
            y0: prev[1],
            x1: x,
            y1: y,
        });
        prev = [x, y];
    }
}

fn push_quad(segs: &mut Vec<Seg>, p0: [f32; 2], p1: [f32; 2], p2: [f32; 2]) {
    const STEPS: usize = 10;
    let mut prev = p0;
    for i in 1..=STEPS {
        let t = i as f32 / STEPS as f32;
        let u = 1.0 - t;
        let x = u * u * p0[0] + 2.0 * u * t * p1[0] + t * t * p2[0];
        let y = u * u * p0[1] + 2.0 * u * t * p1[1] + t * t * p2[1];
        segs.push(Seg {
            x0: prev[0],
            y0: prev[1],
            x1: x,
            y1: y,
        });
        prev = [x, y];
    }
}

fn push_arc(
    segs: &mut Vec<Seg>,
    p0: [f32; 2],
    radii: [f32; 2],
    x_rot_deg: f32,
    flags: [bool; 2],
    p1: [f32; 2],
) {
    if (p0[0] - p1[0]).abs() < 1e-4 && (p0[1] - p1[1]).abs() < 1e-4 {
        return;
    }
    let [mut rx, mut ry] = [radii[0].abs(), radii[1].abs()];
    let [large_arc, sweep] = flags;
    if rx < 1e-4 || ry < 1e-4 {
        segs.push(Seg {
            x0: p0[0],
            y0: p0[1],
            x1: p1[0],
            y1: p1[1],
        });
        return;
    }
    let phi = x_rot_deg.to_radians();
    let (sin_p, cos_p) = phi.sin_cos();
    let dx2 = (p0[0] - p1[0]) * 0.5;
    let dy2 = (p0[1] - p1[1]) * 0.5;
    let x1p = cos_p * dx2 + sin_p * dy2;
    let y1p = -sin_p * dx2 + cos_p * dy2;

    let lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lam > 1.0 {
        let s = lam.sqrt();
        rx *= s;
        ry *= s;
    }
    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let num = (rx2 * ry2 - rx2 * y1p * y1p - ry2 * x1p * x1p).max(0.0);
    let den = (rx2 * y1p * y1p + ry2 * x1p * x1p).max(1e-6);
    let k = (num / den).sqrt() * if large_arc == sweep { -1.0 } else { 1.0 };
    let cxp = k * (rx * y1p) / ry;
    let cyp = k * (-ry * x1p) / rx;

    let cx = cos_p * cxp - sin_p * cyp + (p0[0] + p1[0]) * 0.5;
    let cy = sin_p * cxp + cos_p * cyp + (p0[1] + p1[1]) * 0.5;

    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| -> f32 {
        let dot = ux * vx + uy * vy;
        let det = ux * vy - uy * vx;
        det.atan2(dot)
    };
    let v1x = (x1p - cxp) / rx;
    let v1y = (y1p - cyp) / ry;
    let v2x = (-x1p - cxp) / rx;
    let v2y = (-y1p - cyp) / ry;
    let theta1 = angle(1.0, 0.0, v1x, v1y);
    let mut dtheta = angle(v1x, v1y, v2x, v2y);
    if !sweep && dtheta > 0.0 {
        dtheta -= std::f32::consts::TAU;
    } else if sweep && dtheta < 0.0 {
        dtheta += std::f32::consts::TAU;
    }

    let steps = ((dtheta.abs() / (std::f32::consts::PI / 12.0)).ceil() as usize).clamp(4, 32);
    let mut prev = p0;
    for i in 1..=steps {
        let th = theta1 + dtheta * (i as f32 / steps as f32);
        let (st, ct) = th.sin_cos();
        let x = cx + cos_p * (rx * ct) - sin_p * (ry * st);
        let y = cy + sin_p * (rx * ct) + cos_p * (ry * st);
        segs.push(Seg {
            x0: prev[0],
            y0: prev[1],
            x1: x,
            y1: y,
        });
        prev = [x, y];
    }
}

fn parse_svg_subpaths(path: &str) -> Vec<Vec<Seg>> {
    let mut subpaths: Vec<Vec<Seg>> = Vec::new();
    let mut cur_sub: Vec<Seg> = Vec::new();
    let mut parser = PathParser::new(path);
    let mut cmd = b'M';
    let mut cur = [0.0_f32, 0.0_f32];
    let mut start = [0.0_f32, 0.0_f32];
    let mut last_cubic_ctrl: Option<[f32; 2]> = None;
    let mut last_quad_ctrl: Option<[f32; 2]> = None;

    loop {
        if let Some(next_cmd) = parser.peek_cmd() {
            cmd = next_cmd;
            if cmd == b'Z' || cmd == b'z' {
                if !cur_sub.is_empty() || (cur[0] - start[0]).abs() > 1e-4 || (cur[1] - start[1]).abs() > 1e-4 {
                    cur_sub.push(Seg {
                        x0: cur[0],
                        y0: cur[1],
                        x1: start[0],
                        y1: start[1],
                    });
                }
                cur = start;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
                continue;
            }
        } else if parser.pos >= parser.bytes.len() {
            break;
        }

        let rel = cmd.is_ascii_lowercase();
        let upper = cmd.to_ascii_uppercase();
        match upper {
            b'M' => {
                let (Some(x), Some(y)) = (parser.next_num(), parser.next_num()) else {
                    break;
                };
                if !cur_sub.is_empty() {
                    subpaths.push(std::mem::take(&mut cur_sub));
                }
                cur = if rel { [cur[0] + x, cur[1] + y] } else { [x, y] };
                start = cur;
                cmd = if rel { b'l' } else { b'L' };
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            b'L' => {
                let (Some(x), Some(y)) = (parser.next_num(), parser.next_num()) else {
                    break;
                };
                let nxt = if rel { [cur[0] + x, cur[1] + y] } else { [x, y] };
                cur_sub.push(Seg {
                    x0: cur[0],
                    y0: cur[1],
                    x1: nxt[0],
                    y1: nxt[1],
                });
                cur = nxt;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            b'H' => {
                let Some(x) = parser.next_num() else { break };
                let nx = if rel { cur[0] + x } else { x };
                cur_sub.push(Seg {
                    x0: cur[0],
                    y0: cur[1],
                    x1: nx,
                    y1: cur[1],
                });
                cur[0] = nx;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            b'V' => {
                let Some(y) = parser.next_num() else { break };
                let ny = if rel { cur[1] + y } else { y };
                cur_sub.push(Seg {
                    x0: cur[0],
                    y0: cur[1],
                    x1: cur[0],
                    y1: ny,
                });
                cur[1] = ny;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            b'C' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    parser.next_num(),
                    parser.next_num(),
                    parser.next_num(),
                    parser.next_num(),
                    parser.next_num(),
                    parser.next_num(),
                ) else {
                    break;
                };
                let p1 = if rel { [cur[0] + x1, cur[1] + y1] } else { [x1, y1] };
                let p2 = if rel { [cur[0] + x2, cur[1] + y2] } else { [x2, y2] };
                let p3 = if rel { [cur[0] + x, cur[1] + y] } else { [x, y] };
                push_cubic(&mut cur_sub, cur, p1, p2, p3);
                last_cubic_ctrl = Some(p2);
                last_quad_ctrl = None;
                cur = p3;
            }
            b'S' => {
                let (Some(x2), Some(y2), Some(x), Some(y)) = (
                    parser.next_num(),
                    parser.next_num(),
                    parser.next_num(),
                    parser.next_num(),
                ) else {
                    break;
                };
                let p1 = last_cubic_ctrl
                    .map(|c| [2.0 * cur[0] - c[0], 2.0 * cur[1] - c[1]])
                    .unwrap_or(cur);
                let p2 = if rel { [cur[0] + x2, cur[1] + y2] } else { [x2, y2] };
                let p3 = if rel { [cur[0] + x, cur[1] + y] } else { [x, y] };
                push_cubic(&mut cur_sub, cur, p1, p2, p3);
                last_cubic_ctrl = Some(p2);
                last_quad_ctrl = None;
                cur = p3;
            }
            b'Q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) = (
                    parser.next_num(),
                    parser.next_num(),
                    parser.next_num(),
                    parser.next_num(),
                ) else {
                    break;
                };
                let p1 = if rel { [cur[0] + x1, cur[1] + y1] } else { [x1, y1] };
                let p2 = if rel { [cur[0] + x, cur[1] + y] } else { [x, y] };
                push_quad(&mut cur_sub, cur, p1, p2);
                last_quad_ctrl = Some(p1);
                last_cubic_ctrl = None;
                cur = p2;
            }
            b'T' => {
                let (Some(x), Some(y)) = (parser.next_num(), parser.next_num()) else {
                    break;
                };
                let p1 = last_quad_ctrl
                    .map(|c| [2.0 * cur[0] - c[0], 2.0 * cur[1] - c[1]])
                    .unwrap_or(cur);
                let p2 = if rel { [cur[0] + x, cur[1] + y] } else { [x, y] };
                push_quad(&mut cur_sub, cur, p1, p2);
                last_quad_ctrl = Some(p1);
                last_cubic_ctrl = None;
                cur = p2;
            }
            b'A' => {
                let (Some(rx), Some(ry), Some(rot), Some(la), Some(sw), Some(x), Some(y)) = (
                    parser.next_num(),
                    parser.next_num(),
                    parser.next_num(),
                    parser.next_flag(),
                    parser.next_flag(),
                    parser.next_num(),
                    parser.next_num(),
                ) else {
                    break;
                };
                let p1 = if rel { [cur[0] + x, cur[1] + y] } else { [x, y] };
                push_arc(&mut cur_sub, cur, [rx, ry], rot, [la, sw], p1);
                cur = p1;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            _ => break,
        }
    }
    if !cur_sub.is_empty() {
        subpaths.push(cur_sub);
    }
    subpaths
}

#[inline]
fn dist_sq_seg(px: f32, py: f32, s: Seg) -> f32 {
    let vx = s.x1 - s.x0;
    let vy = s.y1 - s.y0;
    let len2 = vx * vx + vy * vy;
    if len2 <= 1e-8 {
        return (px - s.x0) * (px - s.x0) + (py - s.y0) * (py - s.y0);
    }
    let t = (((px - s.x0) * vx + (py - s.y0) * vy) / len2).clamp(0.0, 1.0);
    let dx = px - (s.x0 + t * vx);
    let dy = py - (s.y0 + t * vy);
    dx * dx + dy * dy
}

#[inline]
fn point_in_nonzero(px: f32, py: f32, subpaths: &[Vec<Seg>]) -> bool {
    let mut winding = 0i32;
    for sub in subpaths {
        for &s in sub {
            if s.y0 <= py {
                if s.y1 > py && ((s.x1 - s.x0) * (py - s.y0) - (px - s.x0) * (s.y1 - s.y0)) > 0.0
                {
                    winding += 1;
                }
            } else if s.y1 <= py
                && ((s.x1 - s.x0) * (py - s.y0) - (px - s.x0) * (s.y1 - s.y0)) < 0.0
            {
                winding -= 1;
            }
        }
    }
    winding != 0
}

/// Rasterizes an `IconKey` from its `24x24` SVG path into a `px_size x px_size` UNORM
/// premultiplied white-alpha `ColorImage` (4x4 supersampled).
pub fn rasterize_icon(key: IconKey, px_size: u32) -> ColorImage {
    let dim = px_size.clamp(8, 128) as usize;
    let layers = layers_for(key);
    let parsed: Vec<(Vec<Vec<Seg>>, PaintMode)> = layers
        .iter()
        .map(|l| (parse_svg_subpaths(l.path), l.mode))
        .collect();

    let mut out = ColorImage::new([dim, dim], Color32::TRANSPARENT);
    let scale = 24.0 / dim as f32;
    const SS: usize = 4;
    let inv_ss = 1.0 / SS as f32;
    let total_samples = (SS * SS) as f32;

    for py in 0..dim {
        for px in 0..dim {
            let mut hits = 0u32;
            for sy in 0..SS {
                let vy = (py as f32 + (sy as f32 + 0.5) * inv_ss) * scale;
                for sx in 0..SS {
                    let vx = (px as f32 + (sx as f32 + 0.5) * inv_ss) * scale;
                    let mut covered = false;
                    for (subpaths, mode) in &parsed {
                        match *mode {
                            PaintMode::Fill => {
                                if point_in_nonzero(vx, vy, subpaths) {
                                    covered = true;
                                    break;
                                }
                            }
                            PaintMode::Stroke(w) => {
                                let r2 = (w * 0.5) * (w * 0.5);
                                if subpaths
                                    .iter()
                                    .any(|sub| sub.iter().any(|&s| dist_sq_seg(vx, vy, s) <= r2))
                                {
                                    covered = true;
                                    break;
                                }
                            }
                        }
                    }
                    if covered {
                        hits += 1;
                    }
                }
            }
            if hits > 0 {
                let cov = ((hits as f32 / total_samples) * 255.0).round() as u8;
                out.pixels[py * dim + px] = Color32::from_rgba_premultiplied(cov, cov, cov, cov);
            }
        }
    }
    out
}

const ICON_ATLAS_INIT_DIM: usize = 256;
const ICON_ATLAS_PAD: usize = 1;

#[derive(Clone)]
struct IconAtlas {
    width: usize,
    height: usize,
    cursor_x: usize,
    shelf_y: usize,
    shelf_h: usize,
    entries: HashMap<(IconKey, u32), [usize; 4]>,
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
            pos2((rect[0] + rect[2]) as f32 / w, (rect[1] + rect[3]) as f32 / h),
        )
    }

    fn grow_to_fit(&mut self, min_w: usize, min_h: usize) {
        let mut next_w = self.width;
        let mut next_h = self.height;
        while next_w < min_w || next_h < min_h {
            if next_w <= next_h {
                next_w *= 2;
            } else {
                next_h *= 2;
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
    }

    fn get_or_insert(
        &mut self,
        key: IconKey,
        px_size: u32,
        ctx: Option<&egui::Context>,
    ) -> (Option<TextureId>, Rect) {
        if let Some(&rect) = self.entries.get(&(key, px_size)) {
            let tex_id = if let Some(ctx) = ctx {
                let handle = self.handle.get_or_insert_with(|| {
                    ctx.load_texture("bong_svg_icon_atlas", self.image.clone(), TextureOptions::LINEAR)
                });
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
        let mut resized = false;
        if self.shelf_y + slot > self.height || slot > self.width {
            let req_w = self.width.max(slot);
            let req_h = self.height.max(self.shelf_y + slot);
            self.grow_to_fit(req_w, req_h);
            resized = true;
        }

        let slot_x = self.cursor_x;
        let slot_y = self.shelf_y;
        self.cursor_x += slot;
        self.shelf_h = self.shelf_h.max(slot);

        let icon = rasterize_icon(key, px_size);
        let mut patch = ColorImage::new([slot, slot], Color32::TRANSPARENT);
        for y in 0..dim {
            let src_row = &icon.pixels[y * dim..(y + 1) * dim];
            let patch_off = (y + ICON_ATLAS_PAD) * slot + ICON_ATLAS_PAD;
            patch.pixels[patch_off..patch_off + dim].copy_from_slice(src_row);
            let atlas_off = (slot_y + y + ICON_ATLAS_PAD) * self.width + slot_x + ICON_ATLAS_PAD;
            self.image.pixels[atlas_off..atlas_off + dim].copy_from_slice(src_row);
        }

        let inner_rect = [slot_x + ICON_ATLAS_PAD, slot_y + ICON_ATLAS_PAD, dim, dim];
        self.entries.insert((key, px_size), inner_rect);

        let tex_id = ctx.map(|ctx| match self.handle.as_mut() {
            Some(handle) => {
                if resized {
                    handle.set(self.image.clone(), TextureOptions::LINEAR);
                } else {
                    handle.set_partial([slot_x, slot_y], patch, TextureOptions::LINEAR);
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
                id
            }
        });
        (tex_id, self.uv_for(inner_rect))
    }
}

/// Paints a crisp Lucide glyph or shared-atlas SVG icon centered at `center` with logical side `size`.
pub fn paint_icon(
    painter: &Painter,
    key: IconKey,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    if let Some(ch) = lucide_glyph(key) {
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        painter.text(
            center,
            egui::Align2::CENTER_CENTER,
            s,
            crate::ui::fonts::icon_font(size),
            color,
        );
        return;
    }
    let ctx = painter.ctx();
    let ppp = ctx.pixels_per_point().max(1.0);
    let px_size = (size * ppp).round().clamp(12.0, 96.0) as u32;
    let atlas_id = Id::new("bong_svg_icon_atlas");
    let holder = ctx.data_mut(|d| {
        Arc::clone(d.get_temp_mut_or_default::<Arc<std::sync::Mutex<IconAtlas>>>(atlas_id))
    });
    let (tex_id, uv_rect) = {
        let mut atlas = holder.lock().unwrap_or_else(|e| e.into_inner());
        let (id_opt, uv) = atlas.get_or_insert(key, px_size, Some(ctx));
        (id_opt.expect("ctx provided"), uv)
    };
    let half = size * 0.5;
    let rect = Rect::from_min_max(
        pos2(center.x - half, center.y - half),
        pos2(center.x + half, center.y + half),
    );
    painter.image(tex_id, rect, uv_rect, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_vector_rasterizer_renders_non_empty_crisp_icons_and_per_preset_queue() {
        for key in [
            IconKey::Gear,
            IconKey::SpeakerMuted,
            IconKey::SpeakerLow,
            IconKey::SpeakerHigh,
            IconKey::HeartOutline,
            IconKey::HeartFilled,
            IconKey::MoreVert,
            IconKey::QueueDefault,
            IconKey::QueueBetterYtm,
            IconKey::QueueSpicy,
            IconKey::QueueClarity,
            IconKey::Home,
            IconKey::Explore,
            IconKey::Library,
            IconKey::Reload,
            IconKey::Trash,
        ] {
            let img = rasterize_icon(key, 24);
            assert_eq!(img.size, [24, 24]);
            let lit = img.pixels.iter().filter(|p| p.a() > 0).count();
            assert!(lit > 16, "{key:?} rendered too few pixels ({lit})");
            assert!(lit < 24 * 24 - 16, "{key:?} should not fill entire canvas ({lit})");
            // Verify UNORM premultiplied invariant (r == g == b == a).
            assert!(img
                .pixels
                .iter()
                .all(|p| p.r() == p.a() && p.g() == p.a() && p.b() == p.a()));
        }

        // Gear center hole must be empty (not a filled disc or bullseye dot).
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

        // Per-preset Queue icon routing.
        assert_eq!(queue_icon_for_preset(PresetId::BetterYtm), IconKey::QueueBetterYtm);
        assert_eq!(queue_icon_for_preset(PresetId::Spicy), IconKey::QueueSpicy);
        assert_eq!(queue_icon_for_preset(PresetId::Clarity), IconKey::QueueClarity);
        assert_eq!(queue_icon_for_preset(PresetId::AppleMusicRefine), IconKey::QueueDefault);
        assert_eq!(queue_icon_for_preset(PresetId::Fluent), IconKey::QueueDefault);
    }

    #[test]
    fn vector_icon_atlas_packs_uvs_without_overlap_preserves_pixels_and_grows() {
        let mut atlas = IconAtlas::new(64, 64);
        let keys = [
            (IconKey::Play, 24u32),
            (IconKey::HeartFilled, 24u32),
            (IconKey::Reload, 24u32),
            (IconKey::Trash, 24u32),
            (IconKey::QueueBetterYtm, 24u32),
            (IconKey::QueueSpicy, 32u32),
            (IconKey::QueueClarity, 32u32),
        ];

        let mut uvs = Vec::new();
        for &(k, sz) in &keys {
            let (_, uv) = atlas.get_or_insert(k, sz, None);
            assert!(uv.min.x > 0.0 && uv.min.y > 0.0);
            assert!(uv.max.x < 1.0 && uv.max.y < 1.0);
            assert!(uv.width() > 0.0 && uv.height() > 0.0);
            // Lookup idempotency: repeated lookup returns exact same UV without allocating a new slot.
            let (_, uv_again) = atlas.get_or_insert(k, sz, None);
            assert_eq!(uv, uv_again);
            uvs.push(uv);
        }

        // Atlas must have grown cleanly beyond 64x64 to fit all icons + 1px borders.
        assert!(atlas.width >= 64 && atlas.height >= 128);
        assert_eq!(atlas.entries.len(), keys.len());

        // Verify normalized UV rects never overlap once mapped to current atlas pixels.
        let px_rects: Vec<Rect> = keys
            .iter()
            .map(|&(k, sz)| {
                let r = atlas.entries[&(k, sz)];
                Rect::from_min_size(
                    pos2(r[0] as f32, r[1] as f32),
                    egui::vec2(r[2] as f32, r[3] as f32),
                )
            })
            .collect();
        for i in 0..px_rects.len() {
            for j in (i + 1)..px_rects.len() {
                assert!(
                    !px_rects[i].intersects(px_rects[j]),
                    "atlas slots {i} and {j} overlap: {:?} vs {:?}",
                    px_rects[i],
                    px_rects[j]
                );
            }
        }

        // Verify exact pixel fidelity and 1px transparent padding border for HeartFilled.
        let [hx, hy, hw, hh] = atlas.entries[&(IconKey::HeartFilled, 24)];
        let expected = rasterize_icon(IconKey::HeartFilled, 24);
        for y in 0..hh {
            for x in 0..hw {
                assert_eq!(
                    atlas.image.pixels[(hy + y) * atlas.width + (hx + x)],
                    expected.pixels[y * hw + x]
                );
            }
        }
        assert_eq!(
            atlas.image.pixels[(hy - 1) * atlas.width + hx],
            Color32::TRANSPARENT
        );
        assert_eq!(
            atlas.image.pixels[hy * atlas.width + (hx - 1)],
            Color32::TRANSPARENT
        );

        // Verify live egui Context sharing: multiple non-Lucide icons share ONE TextureId.
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(200.0, 100.0));
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let p = ctx.layer_painter(egui::LayerId::background());
                paint_icon(&p, IconKey::Play, pos2(30.0, 50.0), 20.0, Color32::WHITE);
                paint_icon(&p, IconKey::Reload, pos2(80.0, 50.0), 20.0, Color32::WHITE);
                paint_icon(&p, IconKey::HeartFilled, pos2(130.0, 50.0), 20.0, Color32::WHITE);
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
        assert_eq!(tex_ids.len(), 1, "all SVG icons must batch onto 1 shared TextureId");
    }
}
