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

const fn default_true() -> bool {
    true
}

/// Persisted system tray and Mini Player preferences stored in `config.json`.
/// Uses `#[serde(default)]` for full backward compatibility with legacy configs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemConfig {
    #[serde(default = "default_true")]
    pub close_to_tray: bool,
    #[serde(default)]
    pub mini_player_pos: Option<(i32, i32)>,
}

impl Default for SystemConfig {
    fn default() -> Self {
        Self {
            close_to_tray: true,
            mini_player_pos: None,
        }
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
    fn system_config_defaults_close_to_tray_true_and_loads_legacy_json() {
        let cfg: SystemConfig = serde_json::from_str("{}").expect("empty json");
        assert!(cfg.close_to_tray);
        assert_eq!(cfg.mini_player_pos, None);
    }

    #[test]
    fn system_config_serde_roundtrip_preserves_close_to_tray_and_mini_pos() {
        let cfg = SystemConfig {
            close_to_tray: false,
            mini_player_pos: Some((1480, 920)),
        };
        let raw = serde_json::to_string(&cfg).expect("serialize");
        let parsed: SystemConfig = serde_json::from_str(&raw).expect("deserialize");
        assert_eq!(parsed, cfg);
    }
}
