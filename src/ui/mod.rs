pub mod arrive;
pub mod artwork;
pub mod classic;
pub mod color;
pub mod fonts;
pub mod hotkeys;
pub mod i18n;
pub mod m3e;
pub mod mascot;
pub mod row_drag;
pub mod seek_wheel;
pub mod state;
pub mod volume_wheel;
pub mod wallpaper;
pub mod wheel;
pub mod window_frame;

use serde::{Deserialize, Serialize};

pub use state::WindowActions;

/// Top-level UI shell family boundary (`Classic` shipped; `M3e` and `Rice` isolated for future waves).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeFamily {
    #[default]
    Classic,
    M3e,
    Rice,
}

impl ThemeFamily {
    pub const ALL: [ThemeFamily; 3] = [Self::Classic, Self::M3e, Self::Rice];

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Classic => "Classic (ytm-rs)",
            Self::M3e => "M3E Tonal",
            Self::Rice => "Linux Rice",
        }
    }

    pub const fn is_available(self) -> bool {
        matches!(self, Self::Classic)
    }
}

/// Dispatches frame rendering & transient UI state to the active `ThemeFamily` shell.
pub enum UiShell {
    Classic(classic::ClassicShell),
}

impl UiShell {
    pub fn classic(&self) -> &classic::ClassicShell {
        match self {
            Self::Classic(c) => c,
        }
    }

    pub fn classic_mut(&mut self) -> &mut classic::ClassicShell {
        match self {
            Self::Classic(c) => c,
        }
    }

    pub fn apply_initial(&self, ctx: &egui::Context) {
        match self {
            Self::Classic(c) => c.apply_initial(ctx),
        }
    }

    pub fn clear_rgba(&self) -> [f32; 4] {
        match self {
            Self::Classic(c) => c.theme.clear_rgba(),
        }
    }

    pub fn smooth_scroll(&self) -> bool {
        match self {
            Self::Classic(c) => c.appearance.smooth_scroll,
        }
    }

    pub fn has_active_animation(&self) -> bool {
        match self {
            Self::Classic(c) => c.has_active_animation(),
        }
    }

    pub fn has_active_scroll(&self) -> bool {
        match self {
            Self::Classic(c) => c.has_active_scroll(),
        }
    }

    pub fn take_tab_changed(&mut self) -> bool {
        match self {
            Self::Classic(c) => c.take_tab_changed(),
        }
    }
}
