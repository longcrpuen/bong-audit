pub mod arrive;
pub mod artwork;
pub mod home_explore;
pub mod icons;
pub mod overlays;
pub mod player_bar;
pub mod preset;
pub mod search_bar;
pub mod search_view;
pub mod settings_view;
pub mod shell;
pub mod skeleton;
pub mod theme;
pub mod track_row;
pub mod views;
pub mod wheel;

use winit::window::ResizeDirection;

/// Uniform inner padding placed inside each tab's `ScrollArea` so the floating vertical
/// scrollbar sits flush against the window right edge without overlapping page controls.
pub const PAGE_CONTENT_MARGIN: egui::Margin = egui::Margin::symmetric(24, 20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavDestination {
    Home,
    Explore,
    Search,
    Library,
    Settings,
    Artist,
}

impl NavDestination {
    /// Returns a distinct vertical `ScrollArea` salt per tab so scrolling in one tab
    /// never leaks into or shifts another tab.
    pub fn scroll_id_salt(self) -> &'static str {
        match self {
            Self::Home => "bong_tab_home_scroll",
            Self::Explore => "bong_tab_explore_scroll",
            Self::Search => "bong_tab_search_scroll",
            Self::Library => "bong_tab_library_scroll",
            Self::Settings => "bong_tab_settings_scroll",
            Self::Artist => "bong_tab_artist_scroll",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibrarySubTab {
    History,
    Liked,
}

/// Reserved empty slot anchors for the next mini-wave Living Cloud Mascot Engine.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MascotSlots {
    pub top_left_rect: Option<egui::Rect>,
    pub above_player_rect: Option<egui::Rect>,
}

#[derive(Debug, Default)]
pub struct WindowActions {
    pub start_drag: bool,
    pub toggle_maximize: bool,
    pub minimize: bool,
    pub close: bool,
    pub start_resize: Option<ResizeDirection>,
}

/// Formats a millisecond duration as `MM:SS` (`< 1h`) or `H:MM:SS` (`>= 1h`).
pub fn format_duration_ms(ms: u64) -> String {
    let total_secs = ms / 1000;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::format_duration_ms;

    #[test]
    fn format_duration_ms_handles_minutes_and_hours() {
        assert_eq!(format_duration_ms(0), "00:00");
        assert_eq!(format_duration_ms(999), "00:00");
        assert_eq!(format_duration_ms(366_000), "06:06");
        assert_eq!(format_duration_ms(3_599_000), "59:59");
        assert_eq!(format_duration_ms(3_599_999), "59:59");
        assert_eq!(format_duration_ms(3_600_000), "1:00:00");
        assert_eq!(format_duration_ms(5_825_000), "1:37:05");
        assert_eq!(format_duration_ms(11_888_000), "3:18:08");
        assert_eq!(format_duration_ms(36_000_000), "10:00:00");
    }
}
