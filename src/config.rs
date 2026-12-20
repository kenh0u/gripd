use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub backend: String,
    pub pointer: PointerConfig,
    pub scroll: ScrollConfig,
    pub led: LedConfig,
    pub actions: ActionsConfig,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct PointerConfig {
    /// Normalized radial deadzone in [0.0, 1.0] (Ally default: 4500/32768 ≈ 0.1373).
    pub deadzone: f64,
    /// Maximum cursor velocity in px/s at full stick deflection.
    pub max_speed: f64,
    /// Frame update rate in Hz.
    pub frame_hz: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ScrollConfig {
    /// Trigger activation threshold in [0.0, 1.0] (default ~0.20, matching >50/255).
    pub trigger_threshold: f64,
    /// Normalized stick vertical deadzone in [0.0, 1.0].
    pub deadzone: f64,
    /// Base scroll speed multiplier (notches/s at full deflection).
    pub speed: f64,
    /// Non-linear response exponent.
    pub exponent: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct LedConfig {
    pub enabled: bool,
    /// Lower brightness bound (when screen is off / 0%).
    pub min_brightness: f64,
    /// Upper brightness bound (when screen is 100%).
    pub max_brightness: f64,
    /// Minimum seconds between consecutive LED writes.
    pub write_min_interval_secs: f64,
    /// Periodic repaint interval to suppress MCU firmware drift.
    pub repaint_interval_secs: f64,
    /// Battery sysfs device name (e.g. "BAT0" on Ally X, "BAT1" on Claw).
    pub battery_device: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ActionsConfig {
    /// Command invoked on X short tap (no chord).
    pub overview_cmd: Vec<String>,
    /// Command invoked on Menu/Start press (without Mod).
    pub menu_cmd: Vec<String>,
    /// Command invoked on Mod + Menu/Start press.
    pub menu_mod_cmd: Vec<String>,
    /// Command invoked on left-bottom (Command Center) tap.
    pub left_side_cmd: Vec<String>,
    /// Command invoked on right-bottom (Armoury Crate) tap.
    pub right_side_cmd: Vec<String>,
    /// Max tap duration in milliseconds for X short-tap Overview trigger.
    pub mod_tap_max_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            backend: "auto".to_string(),
            pointer: PointerConfig::default(),
            scroll: ScrollConfig::default(),
            led: LedConfig::default(),
            actions: ActionsConfig::default(),
        }
    }
}

impl Default for PointerConfig {
    fn default() -> Self {
        Self {
            deadzone: 4500.0 / 32768.0,
            max_speed: 1900.0,
            frame_hz: 120.0,
        }
    }
}

impl Default for ScrollConfig {
    fn default() -> Self {
        Self {
            trigger_threshold: 50.0 / 255.0,
            deadzone: 4500.0 / 32768.0,
            speed: 16.0,
            exponent: 1.5,
        }
    }
}

impl Default for LedConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            min_brightness: 0.05,
            max_brightness: 0.75,
            write_min_interval_secs: 5.0,
            repaint_interval_secs: 15.0,
            battery_device: "BAT0".to_string(),
        }
    }
}

impl Default for ActionsConfig {
    fn default() -> Self {
        Self {
            overview_cmd: vec!["umbriel".into(), "msg".into(), "overview-toggle".into()],
            menu_cmd: vec![
                "umbriel".into(),
                "msg".into(),
                "window-cycle-primary-extent".into(),
            ],
            menu_mod_cmd: vec![
                "umbriel".into(),
                "msg".into(),
                "window-cycle-primary-extent-back".into(),
            ],
            left_side_cmd: vec!["toggle-osk".into(), "left".into()],
            right_side_cmd: vec!["toggle-osk".into(), "right".into()],
            mod_tap_max_ms: 250,
        }
    }
}

impl Config {
    pub fn load(path: Option<&Path>) -> Result<Self, String> {
        let Some(p) = path else {
            return Ok(Self::default());
        };
        if !p.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(p)
            .map_err(|e| format!("failed to read config {}: {e}", p.display()))?;
        toml::from_str(&raw).map_err(|e| format!("failed to parse config {}: {e}", p.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_matches_ally_semantics() {
        let cfg = Config::default();
        assert!((cfg.pointer.max_speed - 1900.0).abs() < 1e-6);
        assert!((cfg.pointer.deadzone - (4500.0 / 32768.0)).abs() < 1e-6);
        assert!((cfg.scroll.speed - 16.0).abs() < 1e-6);
        assert_eq!(cfg.actions.mod_tap_max_ms, 250);
    }

    #[test]
    fn partial_toml_overrides_cleanly() {
        let parsed: Config = toml::from_str(
            r#"
            backend = "rog_ally_x"
            [pointer]
            max_speed = 2100.0
            [led]
            enabled = false
            "#,
        )
        .unwrap();
        assert_eq!(parsed.backend, "rog_ally_x");
        assert!((parsed.pointer.max_speed - 2100.0).abs() < 1e-6);
        assert!(!parsed.led.enabled);
        assert_eq!(parsed.actions.left_side_cmd, vec!["toggle-osk", "left"]);
    }
}
