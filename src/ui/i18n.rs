//! Lightweight app-wide Vietnamese (default) / English localization helpers.

pub use bong::config::{AppLanguage, CloseAction, localize_soundcloud_shelf_title};

use bong::models::{ChartKind, ExploreGenre};

use crate::ui::classic::preset::PresetId;
use crate::ui::state::{ArtistSubTab, NavDestination, SearchTab, SettingsTab};

/// Returns `vi` when `AppLanguage::Vi` is active, otherwise `en`.
#[inline]
pub fn tr<'a>(lang: AppLanguage, vi: &'a str, en: &'a str) -> &'a str {
    match lang {
        AppLanguage::Vi => vi,
        AppLanguage::En => en,
    }
}

pub fn nav_label(lang: AppLanguage, dest: NavDestination) -> &'static str {
    match dest {
        NavDestination::Home => tr(lang, "Trang chủ", "Home"),
        NavDestination::Explore => tr(lang, "Khám phá", "Explore"),
        NavDestination::Feed => tr(lang, "Bảng tin", "Feed"),
        NavDestination::Search => tr(lang, "Tìm kiếm", "Search"),
        NavDestination::Library => tr(lang, "Thư viện", "Library"),
        NavDestination::Settings => tr(lang, "Cài đặt", "Settings"),
        NavDestination::Artist => tr(lang, "Nghệ sĩ", "Artist"),
    }
}

pub fn settings_tab_label(lang: AppLanguage, tab: SettingsTab) -> &'static str {
    match tab {
        SettingsTab::Appearance => tr(lang, "Giao diện", "Appearance"),
        SettingsTab::Audio => tr(lang, "Âm thanh", "Audio"),
        SettingsTab::Equalizer => "Equalizer",
        SettingsTab::System => tr(lang, "Hệ thống", "System"),
    }
}

pub fn close_action_label(lang: AppLanguage, action: CloseAction) -> &'static str {
    match action {
        CloseAction::MinimizeToTray => tr(lang, "Thu về khay", "Minimize to tray"),
        CloseAction::SwitchToMiniPlayer => "Mini Player",
        CloseAction::Exit => tr(lang, "Thoát hẳn", "Exit app"),
    }
}

pub fn search_tab_label(lang: AppLanguage, tab: SearchTab) -> &'static str {
    match tab {
        SearchTab::All => tr(lang, "Tất cả", "All"),
        SearchTab::Tracks => tr(lang, "Bài hát", "Tracks"),
        SearchTab::Playlists => tr(lang, "Playlist & Album", "Playlists & Albums"),
        SearchTab::Artists => tr(lang, "Nghệ sĩ", "Artists"),
    }
}

pub fn artist_subtab_label(lang: AppLanguage, tab: ArtistSubTab) -> &'static str {
    match tab {
        ArtistSubTab::TopTracks => tr(lang, "Nổi bật", "Popular"),
        ArtistSubTab::LatestTracks => tr(lang, "Mới nhất", "Latest"),
        ArtistSubTab::Playlists => tr(lang, "Playlist & Album", "Playlists & Albums"),
        ArtistSubTab::Reposts => "Reposts",
    }
}

pub fn chart_kind_label(lang: AppLanguage, kind: ChartKind) -> &'static str {
    match kind {
        ChartKind::Top => tr(lang, "Bảng xếp hạng", "Top Charts"),
        ChartKind::Trending => tr(lang, "Mới & Hot", "New & Hot"),
    }
}

pub fn explore_genre_label(lang: AppLanguage, genre: &ExploreGenre) -> &'static str {
    if genre.id == "all-music" {
        tr(lang, "Tất cả", "All")
    } else {
        genre.label
    }
}

pub fn preset_blurb(lang: AppLanguage, preset: PresetId) -> &'static str {
    match preset {
        PresetId::AppleMusicRefine => tr(
            lang,
            "Viên thuốc nổi 60px có bóng, bài hát ở giữa, Đang phát gọn với tiêu đề không viền.",
            "60px floating pill with shadow, centered song info, compact Now Playing.",
        ),
        PresetId::BetterYtm => tr(
            lang,
            "Thanh nổi 90px bo nhẹ, bìa trái 60px, tiến trình ngắn đặt giữa.",
            "90px softly rounded floating bar, 60px left cover, centered slim progress.",
        ),
        PresetId::Spicy => tr(
            lang,
            "Kính mờ 84px, nền bìa bão hòa, Đang phát tiêu đề lớn ở giữa.",
            "84px frosted glass, rich cover backdrop, large centered Now Playing title.",
        ),
        PresetId::Clarity => tr(
            lang,
            "Kính tối sâu sắc, nhấn xanh Spotify, đĩa than nhỏ xoay cạnh bìa.",
            "Deep dark glass, Spotify green accent, spinning mini vinyl beside cover.",
        ),
        PresetId::Fluent => tr(
            lang,
            "Lấy màu hệ thống Windows, chỉ báo thanh bên dạng vạch.",
            "Follows Windows system accent with left-bar sidebar indicator.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bong::models::EXPLORE_GENRES;

    #[test]
    fn tr_switches_between_vietnamese_default_and_english() {
        assert_eq!(AppLanguage::default(), AppLanguage::Vi);
        assert_eq!(tr(AppLanguage::Vi, "Trang chủ", "Home"), "Trang chủ");
        assert_eq!(tr(AppLanguage::En, "Trang chủ", "Home"), "Home");
    }

    #[test]
    fn sidebar_settings_and_page_labels_translate_cleanly() {
        assert_eq!(nav_label(AppLanguage::Vi, NavDestination::Home), "Trang chủ");
        assert_eq!(nav_label(AppLanguage::En, NavDestination::Home), "Home");
        assert_eq!(nav_label(AppLanguage::Vi, NavDestination::Explore), "Khám phá");
        assert_eq!(nav_label(AppLanguage::En, NavDestination::Explore), "Explore");
        assert_eq!(nav_label(AppLanguage::Vi, NavDestination::Feed), "Bảng tin");
        assert_eq!(nav_label(AppLanguage::En, NavDestination::Feed), "Feed");
        assert_eq!(nav_label(AppLanguage::Vi, NavDestination::Library), "Thư viện");
        assert_eq!(nav_label(AppLanguage::En, NavDestination::Library), "Library");
        assert_eq!(nav_label(AppLanguage::Vi, NavDestination::Settings), "Cài đặt");
        assert_eq!(nav_label(AppLanguage::En, NavDestination::Settings), "Settings");

        assert_eq!(settings_tab_label(AppLanguage::Vi, SettingsTab::Appearance), "Giao diện");
        assert_eq!(settings_tab_label(AppLanguage::En, SettingsTab::Appearance), "Appearance");
        assert_eq!(settings_tab_label(AppLanguage::Vi, SettingsTab::Audio), "Âm thanh");
        assert_eq!(settings_tab_label(AppLanguage::En, SettingsTab::Audio), "Audio");
        assert_eq!(settings_tab_label(AppLanguage::Vi, SettingsTab::Equalizer), "Equalizer");
        assert_eq!(settings_tab_label(AppLanguage::En, SettingsTab::Equalizer), "Equalizer");
        assert_eq!(settings_tab_label(AppLanguage::Vi, SettingsTab::System), "Hệ thống");
        assert_eq!(settings_tab_label(AppLanguage::En, SettingsTab::System), "System");

        assert_eq!(
            close_action_label(AppLanguage::Vi, CloseAction::MinimizeToTray),
            "Thu về khay"
        );
        assert_eq!(
            close_action_label(AppLanguage::En, CloseAction::MinimizeToTray),
            "Minimize to tray"
        );
        assert_eq!(
            close_action_label(AppLanguage::Vi, CloseAction::SwitchToMiniPlayer),
            "Mini Player"
        );
        assert_eq!(
            close_action_label(AppLanguage::En, CloseAction::SwitchToMiniPlayer),
            "Mini Player"
        );
        assert_eq!(
            close_action_label(AppLanguage::Vi, CloseAction::Exit),
            "Thoát hẳn"
        );
        assert_eq!(
            close_action_label(AppLanguage::En, CloseAction::Exit),
            "Exit app"
        );

        assert_eq!(search_tab_label(AppLanguage::Vi, SearchTab::All), "Tất cả");
        assert_eq!(search_tab_label(AppLanguage::En, SearchTab::All), "All");
        assert_eq!(artist_subtab_label(AppLanguage::Vi, ArtistSubTab::TopTracks), "Nổi bật");
        assert_eq!(artist_subtab_label(AppLanguage::En, ArtistSubTab::TopTracks), "Popular");
        assert_eq!(chart_kind_label(AppLanguage::Vi, ChartKind::Top), "Bảng xếp hạng");
        assert_eq!(chart_kind_label(AppLanguage::En, ChartKind::Top), "Top Charts");
        assert_eq!(explore_genre_label(AppLanguage::Vi, &EXPLORE_GENRES[0]), "Tất cả");
        assert_eq!(explore_genre_label(AppLanguage::En, &EXPLORE_GENRES[0]), "All");
        assert_eq!(
            localize_soundcloud_shelf_title("More of what you like", AppLanguage::Vi),
            "Có thể bạn sẽ thích"
        );
        assert_eq!(
            localize_soundcloud_shelf_title("More of what you like", AppLanguage::En),
            "More of what you like"
        );
    }

    #[test]
    fn nav_rail_and_settings_render_localized_vi_and_en_labels_immediately() {
        use bong::audio::ProcessMemoryMb;
        use egui::{Pos2, Rect, vec2};

        use crate::ui::classic::chrome::render_nav_rail;
        use crate::ui::classic::pages::settings::render_settings_view;
        use crate::ui::classic::pages::test_support::sample_audio_state;
        use crate::ui::classic::preset::{AppearanceConfig, FLUENT_FALLBACK_ACCENT};
        use crate::ui::classic::theme::BongTheme;
        use crate::ui::fonts::configure_vietnamese_fonts;
        use crate::ui::state::{MascotSlots, WindowActions};

        let collect_texts = |out: &egui::FullOutput| -> Vec<String> {
            fn walk(shape: &egui::Shape, acc: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => acc.push(t.galley.job.text.clone()),
                    egui::Shape::Vec(v) => {
                        for s in v {
                            walk(s, acc);
                        }
                    }
                    _ => {}
                }
            }
            let mut texts = Vec::new();
            for clipped in &out.shapes {
                walk(&clipped.shape, &mut texts);
            }
            texts
        };

        for (lang, expected_nav, expected_settings) in [
            (
                AppLanguage::Vi,
                ["Trang chủ", "Khám phá", "Bảng tin", "Thư viện", "Cài đặt"],
                ["Cài đặt", "Giao diện", "Âm thanh", "Equalizer", "Hệ thống", "Ngôn ngữ"],
            ),
            (
                AppLanguage::En,
                ["Home", "Explore", "Feed", "Library", "Settings"],
                ["Settings", "Appearance", "Audio", "Equalizer", "System", "Language"],
            ),
        ] {
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let mut cfg = AppearanceConfig {
                language: lang,
                ..AppearanceConfig::default()
            };
            let theme = BongTheme::from_appearance(&cfg, None, FLUENT_FALLBACK_ACCENT, false);
            theme.apply(&ctx);
            let state = sample_audio_state(None);
            let ram = ProcessMemoryMb::default();
            let mut active_tab = SettingsTab::Appearance;
            let mut nav = NavDestination::Settings;
            let mut rail_expanded = true;

            let mut out = egui::FullOutput::default();
            for t in [0.0, 2.0] {
                out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 1400.0))),
                        time: Some(t),
                        ..Default::default()
                    },
                    |ctx| {
                        crate::ui::arrive::begin_frame(ctx);
                        crate::ui::arrive::page(ctx, 0.0);
                        let mut slots = MascotSlots::default();
                        let mut win_actions = WindowActions::default();
                        let _ = render_nav_rail(
                            ctx,
                            &theme,
                            220.0,
                            &mut rail_expanded,
                            &mut nav,
                            &mut slots,
                            &mut win_actions,
                        );
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let _ = render_settings_view(
                                ui,
                                &theme,
                                &state,
                                &mut cfg,
                                &mut active_tab,
                                ram,
                                "Mock GPU",
                                false,
                            );
                        });
                    },
                );
            }
            let texts = collect_texts(&out);
            for label in expected_nav {
                assert!(
                    texts.iter().any(|t| t == label),
                    "{lang:?}: missing nav label {label:?} in {texts:?}"
                );
            }
            for label in expected_settings {
                assert!(
                    texts.iter().any(|t| t == label),
                    "{lang:?}: missing settings label {label:?} in {texts:?}"
                );
            }
        }
    }
}
