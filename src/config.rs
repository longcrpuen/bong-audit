use serde::{Deserialize, Serialize};

use crate::audio::eq::{Gains, MAX_DB};

/// Global application display language (`Vi` default, `En`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppLanguage {
    #[default]
    Vi,
    En,
}

/// Backward-compatible alias for code that previously referenced `ShelfTitleLanguage`.
pub type ShelfTitleLanguage = AppLanguage;

/// Localizes standard SoundCloud `/mixed-selections` shelf titles when `Vi` is active.
/// Unknown/custom titles stay intact; `En` returns the original SoundCloud title.
pub fn localize_soundcloud_shelf_title(title: &str, lang: AppLanguage) -> String {
    if lang == AppLanguage::En {
        return title.to_string();
    }
    let trimmed = title.trim();
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "more of what you like" => return "Có thể bạn sẽ thích".to_string(),
        "recently played" => return "Nghe gần đây".to_string(),
        "albums for you" => return "Album dành cho bạn".to_string(),
        "discover with stations" => return "Khám phá qua Đài phát".to_string(),
        "made for you" => return "Dành riêng cho bạn".to_string(),
        "liked by" => return "Được yêu thích".to_string(),
        "play it back" => return "Nghe lại".to_string(),
        "trending by genre" => return "Thịnh hành theo thể loại".to_string(),
        "curated by soundcloud" => return "SoundCloud tuyển chọn".to_string(),
        "exclusive voice notes" => return "Ghi âm độc quyền".to_string(),
        "charts" => return "Bảng xếp hạng".to_string(),
        _ => {}
    }
    if lower.starts_with("mixed for ") {
        if let Some(rest) = trimmed.get("mixed for ".len()..).map(str::trim) {
            if !rest.is_empty() {
                return format!("Mix dành cho {rest}");
            }
        }
    }
    if lower.starts_with("liked by ") {
        if let Some(rest) = trimmed.get("liked by ".len()..).map(str::trim) {
            if !rest.is_empty() {
                return format!("Được thích bởi {rest}");
            }
        }
    }
    title.to_string()
}

/// Persisted audio DSP and Windows Taskbar ThumbBar preferences stored in `config.json`.
/// Uses `#[serde(default)]` for full backward compatibility with legacy configs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioDspConfig {
    pub eq_enabled: bool,
    pub eq_gains: Gains,
    pub eq_no_clip: bool,
    pub dynamic_loudness: bool,
    pub late_night: bool,
    pub peak_limiter: bool,
    pub taskbar_thumbbar: bool,
}

/// Action taken when closing the main window (`×` / `CloseRequested`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseAction {
    #[default]
    MinimizeToTray,
    SwitchToMiniPlayer,
    Exit,
}

impl CloseAction {
    pub const ALL: [Self; 3] = [Self::MinimizeToTray, Self::SwitchToMiniPlayer, Self::Exit];
}

/// Persisted system tray and Mini Player preferences stored in `config.json`.
/// Supports backward-compatible deserialization from legacy `close_to_tray: bool`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct SystemConfig {
    pub close_action: CloseAction,
    pub mini_player_pos: Option<(i32, i32)>,
}

impl<'de> Deserialize<'de> for SystemConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct RawSystemConfig {
            #[serde(default)]
            close_action: Option<CloseAction>,
            #[serde(default)]
            close_to_tray: Option<bool>,
            #[serde(default)]
            mini_player_pos: Option<(i32, i32)>,
        }

        let raw = RawSystemConfig::deserialize(deserializer)?;
        let close_action = match (raw.close_action, raw.close_to_tray) {
            (Some(action), _) => action,
            (None, Some(true)) => CloseAction::MinimizeToTray,
            (None, Some(false)) => CloseAction::Exit,
            (None, None) => CloseAction::default(),
        };
        Ok(Self {
            close_action,
            mini_player_pos: raw.mini_player_pos,
        })
    }
}

impl Default for AudioDspConfig {
    fn default() -> Self {
        Self {
            eq_enabled: false,
            eq_gains: [0.0; 10],
            eq_no_clip: true,
            dynamic_loudness: false,
            late_night: false,
            peak_limiter: true,
            taskbar_thumbbar: true,
        }
    }
}

impl AudioDspConfig {
    pub fn sanitize(&mut self) {
        for g in &mut self.eq_gains {
            if !g.is_finite() {
                *g = 0.0;
            } else {
                *g = g.clamp(-MAX_DB, MAX_DB);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_json_missing_dsp_fields_loads_safe_defaults() {
        let cfg: AudioDspConfig = serde_json::from_str("{}").expect("empty json");
        assert!(!cfg.eq_enabled);
        assert_eq!(cfg.eq_gains, [0.0; 10]);
        assert!(cfg.eq_no_clip);
        assert!(!cfg.dynamic_loudness);
        assert!(!cfg.late_night);
        assert!(cfg.peak_limiter);
        assert!(cfg.taskbar_thumbbar);
    }

    #[test]
    fn partial_json_and_out_of_range_gains_sanitize_cleanly() {
        let raw = r#"{"eq_enabled": true, "dynamic_loudness": true, "eq_gains": [99.0, -50.0, 3.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 12.0]}"#;
        let mut cfg: AudioDspConfig = serde_json::from_str(raw).expect("partial json");
        cfg.eq_gains[3] = f32::NAN;
        cfg.eq_gains[4] = f32::INFINITY;
        cfg.sanitize();

        assert!(cfg.eq_enabled);
        assert!(cfg.dynamic_loudness);
        assert!(cfg.eq_no_clip);
        assert!(!cfg.late_night);
        assert!(cfg.peak_limiter);
        assert!(cfg.taskbar_thumbbar);
        assert_eq!(cfg.eq_gains[0], MAX_DB);
        assert_eq!(cfg.eq_gains[1], -MAX_DB);
        assert_eq!(cfg.eq_gains[2], 3.5);
        assert_eq!(cfg.eq_gains[3], 0.0);
        assert_eq!(cfg.eq_gains[4], 0.0);
        assert_eq!(cfg.eq_gains[9], MAX_DB);
    }

    #[test]
    fn shelf_title_localization_covers_vi_en_dynamic_prefixes_and_custom_titles() {
        assert_eq!(ShelfTitleLanguage::default(), ShelfTitleLanguage::Vi);

        let cases = [
            ("More of what you like", "Có thể bạn sẽ thích"),
            ("MORE OF WHAT YOU LIKE", "Có thể bạn sẽ thích"),
            ("Recently Played", "Nghe gần đây"),
            ("Albums for you", "Album dành cho bạn"),
            ("Discover with Stations", "Khám phá qua Đài phát"),
            ("Made for you", "Dành riêng cho bạn"),
            ("Mixed for Long", "Mix dành cho Long"),
            ("mixed for  Bông User ", "Mix dành cho Bông User"),
            ("Liked By", "Được yêu thích"),
            ("Liked by Lofi Girl", "Được thích bởi Lofi Girl"),
            ("Play it back", "Nghe lại"),
            ("Trending by genre", "Thịnh hành theo thể loại"),
            ("Curated by SoundCloud", "SoundCloud tuyển chọn"),
            ("Exclusive Voice Notes", "Ghi âm độc quyền"),
            ("Charts", "Bảng xếp hạng"),
            ("Custom Underground Picks", "Custom Underground Picks"),
        ];

        for (raw, expected_vi) in cases {
            assert_eq!(
                localize_soundcloud_shelf_title(raw, ShelfTitleLanguage::Vi),
                expected_vi,
                "Vi mismatch for {raw:?}"
            );
            assert_eq!(
                localize_soundcloud_shelf_title(raw, ShelfTitleLanguage::En),
                raw,
                "En must keep original title for {raw:?}"
            );
        }
    }

    #[test]
    fn system_config_defaults_and_migrates_legacy_close_to_tray() {
        let empty: SystemConfig = serde_json::from_str("{}").expect("empty json");
        assert_eq!(empty.close_action, CloseAction::MinimizeToTray);
        assert_eq!(empty.mini_player_pos, None);

        let legacy_true: SystemConfig =
            serde_json::from_str(r#"{"close_to_tray": true}"#).expect("legacy true");
        assert_eq!(legacy_true.close_action, CloseAction::MinimizeToTray);

        let legacy_false: SystemConfig =
            serde_json::from_str(r#"{"close_to_tray": false, "mini_player_pos": [100, 200]}"#)
                .expect("legacy false");
        assert_eq!(legacy_false.close_action, CloseAction::Exit);
        assert_eq!(legacy_false.mini_player_pos, Some((100, 200)));

        // Explicit close_action takes precedence over legacy close_to_tray if both are present.
        let both: SystemConfig =
            serde_json::from_str(r#"{"close_action": "switch_to_mini_player", "close_to_tray": false}"#)
                .expect("both fields");
        assert_eq!(both.close_action, CloseAction::SwitchToMiniPlayer);
    }

    #[test]
    fn system_config_serde_roundtrip_preserves_all_close_actions_and_mini_pos() {
        for action in CloseAction::ALL {
            let cfg = SystemConfig {
                close_action: action,
                mini_player_pos: Some((1480, 920)),
            };
            let raw = serde_json::to_string(&cfg).expect("serialize");
            assert!(!raw.contains("close_to_tray"));
            let parsed: SystemConfig = serde_json::from_str(&raw).expect("deserialize");
            assert_eq!(parsed, cfg);
        }
    }
}
