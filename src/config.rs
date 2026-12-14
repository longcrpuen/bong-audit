use serde::{Deserialize, Serialize};

use crate::audio::eq::{Gains, MAX_DB};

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
}
